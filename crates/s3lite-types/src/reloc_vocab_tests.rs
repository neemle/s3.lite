//! The small vocabulary of the relocated stems: admin errors, deleted objects, the lock context, metadata clean-up and the
//! readers of object PUT and GET.
use crate::reloc::locking::{LockContext, NsObjects};
use crate::reloc::misc::{
    HTTPS_SCHEME, HTTP_SCHEME, ROLLBACK_ID_KEY, clean_metadata, clean_metadata_keys, extract_e_tag,
    get_url_scheme, kms_key_id_from_metadata, must_get_uuid, must_get_uuid_bytes,
    remove_standard_storage_class,
};
use crate::reloc::replication::ReplicationState;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::reloc::replication::{replication_statuses_map, version_purge_statuses_map};
use crate::reloc::usage::{
    AdminError, DeleteMarkerMTime, DeletedObject, ERR_TIER_BACKEND_IN_USE,
    ERR_TIER_BACKEND_NOT_EMPTY, ERR_TIER_INVALID_CONFIG, ERR_TIER_MISSING_CREDENTIALS,
    ERR_TIER_TYPE_UNSUPPORTED, ObjectToDelete, ObjectV,
};
use s3lite_bucket_rules::internal::bucket::replication;
use s3lite_crypto::internal::crypto;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

fn map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

// ---- admin errors and deleted objects ----

#[test]
fn an_admin_error_is_its_message() {
    let error = AdminError { code: "Code".into(), message: "something failed".into(), status_code: 500 };
    assert_eq!(error.error(), "something failed");
    assert_eq!(error.to_string(), "something failed");
    let boxed: Box<dyn std::error::Error> = Box::new(error);
    assert_eq!(boxed.to_string(), "something failed");
}

#[test]
fn the_tier_errors_carry_their_codes_and_statuses() {
    let errors = [
        (&*ERR_TIER_MISSING_CREDENTIALS, "XMinioAdminTierMissingCredentials", 403),
        (&*ERR_TIER_BACKEND_IN_USE, "XMinioAdminTierBackendInUse", 409),
        (&*ERR_TIER_TYPE_UNSUPPORTED, "XMinioAdminTierTypeUnsupported", 400),
        (&*ERR_TIER_BACKEND_NOT_EMPTY, "XMinioAdminTierBackendNotEmpty", 400),
        (&*ERR_TIER_INVALID_CONFIG, "XMinioAdminTierInvalidConfig", 400),
    ];
    for (error, code, status) in errors {
        assert_eq!((error.code.as_str(), error.status_code), (code, status));
        assert!(!error.message.is_empty());
    }
}

#[test]
fn an_object_to_delete_reads_its_replication_state_from_its_statuses() {
    let object = ObjectToDelete {
        object_v: ObjectV { object_name: "key".into(), version_id: "v1".into() },
        delete_marker_replication_status: "arn1=COMPLETED;arn2=FAILED;".into(),
        version_purge_statuses: "arn1=PENDING;".into(),
        replicate_decision_str: "decision".into(),
        ..Default::default()
    };
    assert_eq!((object.object_name.as_str(), object.version_id.as_str()), ("key", "v1"), "the key and version are the object's own");
    let state = object.replication_state();
    assert_eq!(state.replication_status_internal, "arn1=COMPLETED;arn2=FAILED;");
    assert_eq!(state.version_purge_status_internal, "arn1=PENDING;");
    assert_eq!(state.replicate_decision_str, "decision");
    assert_eq!(state.targets.len(), 2);
    assert_eq!(state.targets["arn2"], *replication::FAILED);
    assert_eq!(state.purge_targets["arn1"], *replication::VERSION_PURGE_PENDING);

    let mut renamed = object.clone();
    renamed.object_name = "other".into();
    assert_eq!(renamed.object_v.object_name, "other", "the key can be changed through the object");
}

#[test]
fn a_deleted_object_reports_the_composite_statuses_of_its_targets() {
    let deleted = DeletedObject {
        replication_state: ReplicationState {
            replication_status_internal: "arn1=COMPLETED;arn2=COMPLETED;".into(),
            targets: replication_statuses_map("arn1=COMPLETED;arn2=COMPLETED;"),
            version_purge_status_internal: "arn1=COMPLETE;arn2=FAILED;".into(),
            purge_targets: version_purge_statuses_map("arn1=COMPLETE;arn2=FAILED;"),
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(deleted.delete_marker_replication_status(), *replication::COMPLETED);
    assert_eq!(deleted.version_purge_status(), *replication::VERSION_PURGE_FAILED);
    assert!(DeletedObject::default().delete_marker_replication_status().empty());
    assert!(DeleteMarkerMTime::default().time.is_none());
}

// ---- locking ----

#[test]
fn lock_objects_are_given_as_one_or_many_names() {
    assert_eq!("a".ns_objects(), ["a"]);
    assert_eq!(String::from("b").ns_objects(), ["b"]);
    assert_eq!(["c", "d"].ns_objects(), ["c", "d"]);
    assert_eq!(vec![String::from("e"), String::from("f")].ns_objects(), ["e", "f"]);
    assert_eq!(["g", "h"][..].ns_objects(), ["g", "h"]);
    assert_eq!((&"i").ns_objects(), ["i"], "a reference gives what it points to");
    assert_eq!((&vec!["j"]).ns_objects(), ["j"]);
}

#[test]
fn a_lock_context_cancels_through_its_function_once_it_has_one() {
    let lock = LockContext::default();
    lock.cancel();
    assert!(lock.cancel.is_none());
    assert!(lock.context().err().is_none(), "the background context lives");

    let calls = Arc::new(AtomicU32::new(0));
    let counted = calls.clone();
    let lock = LockContext { cancel: Some(Arc::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
    })), ..LockContext::default() };
    lock.cancel();
    lock.clone().cancel();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

// ---- metadata ----

#[test]
fn the_url_scheme_follows_tls() {
    assert_eq!((get_url_scheme(true).as_str(), get_url_scheme(false).as_str()), (HTTPS_SCHEME, HTTP_SCHEME));
}

#[test]
fn a_kms_key_is_told_with_its_arn_prefix() {
    assert_eq!(kms_key_id_from_metadata(&HashMap::new()), "");
    assert_eq!(kms_key_id_from_metadata(&map(&[("other", "x")])), "");
    assert_eq!(kms_key_id_from_metadata(&map(&[(crypto::META_KEY_ID, "my-key")])), format!("{}my-key", crypto::ARN_PREFIX));
    let with_prefix = format!("{}other-key", crypto::ARN_PREFIX);
    assert_eq!(kms_key_id_from_metadata(&map(&[(crypto::META_KEY_ID, &with_prefix)])), with_prefix);
}

#[test]
fn the_etag_of_an_object_is_stored_under_its_old_name_too() {
    assert_eq!(extract_e_tag(&map(&[("etag", "new"), ("md5Sum", "old")])), "new");
    assert_eq!(extract_e_tag(&map(&[("md5Sum", "old")])), "old");
    assert_eq!(extract_e_tag(&HashMap::new()), "");
}

#[test]
fn clean_metadata_drops_what_a_client_never_sees() {
    let kept = map(&[("x-amz-meta-color", "red"), ("content-type", "text/plain")]);
    let mut dirty = kept.clone();
    for key in ["md5Sum", "etag", "expires", s3lite_http::internal::http::AMZ_OBJECT_TAGGING, "last-modified", ROLLBACK_ID_KEY] {
        dirty.insert(key.to_string(), "v".to_string());
    }
    dirty.insert("x-amz-storage-class".into(), "STANDARD".into());
    assert_eq!(clean_metadata(dirty.clone()), kept);

    dirty.insert("x-amz-storage-class".into(), "REDUCED_REDUNDANCY".into());
    let cleaned = clean_metadata(dirty);
    assert_eq!(cleaned["x-amz-storage-class"], "REDUCED_REDUNDANCY", "only the standard class is filtered");
    assert_eq!(cleaned.len(), 3);

    assert_eq!(remove_standard_storage_class(map(&[("x-amz-storage-class", "STANDARD")])).len(), 0);
    assert_eq!(remove_standard_storage_class(map(&[("a", "b")])).len(), 1);
    assert_eq!(clean_metadata_keys(map(&[("a", "1"), ("b", "2")]), &["a"]), map(&[("b", "2")]));
}

#[test]
fn generated_identifiers_are_unique_uuids() {
    assert_eq!(must_get_uuid_bytes().len(), 16);
    assert_ne!(must_get_uuid_bytes(), must_get_uuid_bytes());
    assert_eq!(must_get_uuid().len(), 36);
}

// ---- the readers of object PUT and GET ----

mod readers {
    use crate::reloc::readers::{PutObjReader, new_put_obj_reader, seal_e_tag, seal_e_tag_fn};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
    use s3lite_crypto::internal::crypto;
    use s3lite_ctx::Ctx;
    use s3lite_hash::internal::hash;
    use std::sync::Arc;

    fn hash_reader(data: &[u8], disable_md5: bool) -> Arc<hash::Reader> {
        let source = Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(data.to_vec()))));
        let options = hash::Options { size: data.len() as i64, actual_size: data.len() as i64, disable_md5, ..Default::default() };
        Arc::new(hash::new_reader(&Ctx::background(), source, options).unwrap())
    }

    fn read_to_end(reader: &hash::Reader) {
        let mut buffer = [0u8; 64];
        while reader.read_shared(&mut buffer).unwrap() > 0 {}
    }

    #[test]
    fn without_a_client_md5_the_etag_is_random_with_a_part_count() {
        let reader = new_put_obj_reader(hash_reader(b"abc", true));
        let etag = reader.md5_current_hex_string();
        assert_eq!(etag.len(), 34);
        assert!(etag.ends_with("-1"));
        assert_ne!(etag, reader.md5_current_hex_string(), "every call draws a new one");
    }

    #[test]
    fn an_etag_is_sealed_with_the_object_key_unless_the_key_is_empty() {
        assert_eq!(seal_e_tag(crypto::ObjectKey([0; 32]), b"md5"), b"md5");
        let sealed = seal_e_tag(crypto::ObjectKey([7; 32]), b"0123456789abcdef");
        assert!(sealed.len() > 16 && sealed != b"0123456789abcdef");
        let unseal = seal_e_tag_fn(crypto::ObjectKey([0; 32]));
        assert_eq!(unseal(b"x"), b"x");
    }

    #[test]
    fn a_reader_with_encryption_reports_the_sealed_etag() {
        let mut reader = new_put_obj_reader(hash_reader(b"abc", false));
        let plain = reader.md5_current_hex_string();
        assert_eq!(plain, "d41d8cd98f00b204e9800998ecf8427e");
        reader.with_encryption(hash_reader(b"encrypted", false), &crypto::ObjectKey([7; 32])).unwrap();
        assert_eq!(reader.size(), 9, "the encrypted stream is what is stored");
        let sealed = reader.md5_current_hex_string();
        assert!(sealed.len() > 32 && sealed != plain);

        let mut random = new_put_obj_reader(hash_reader(b"abc", true));
        random.with_encryption(hash_reader(b"encrypted", true), &crypto::ObjectKey([7; 32])).unwrap();
        assert!(random.md5_current_hex_string().ends_with("-1"), "a sealed random etag is cut to 32 characters");

        let mut empty = PutObjReader { reader: None, raw_reader: None, checksum_reader: None, seal_md5_fn: None };
        let error = empty.with_encryption(hash_reader(b"x", false), &crypto::ObjectKey([7; 32])).err().unwrap();
        assert_eq!(error.to_string(), "put-object reader uninitialized");
    }

    #[test]
    fn the_checksum_reader_is_replaced_only_by_a_reader() {
        let mut reader = new_put_obj_reader(hash_reader(b"abc", false));
        let replacement = hash_reader(b"other", false);
        reader.set_checksum_reader(None);
        assert!(Arc::ptr_eq(reader.checksum_reader.as_ref().unwrap(), reader.raw_reader.as_ref().unwrap()));
        reader.set_checksum_reader(Some(replacement.clone()));
        assert!(Arc::ptr_eq(reader.checksum_reader.as_ref().unwrap(), &replacement));
    }

    #[test]
    fn the_checksum_of_a_put_is_none_or_the_server_one() {
        let none = PutObjReader { reader: None, raw_reader: None, checksum_reader: None, seal_md5_fn: None };
        assert_eq!(none.content_checksum_type(), hash::CHECKSUM_NONE);
        assert!(none.content_checksum().is_none());
        assert!(none.raw_server_side_checksum_result().is_none());

        // nothing asked for: no type, no checksum
        let plain = new_put_obj_reader(hash_reader(b"abc", false));
        assert_eq!(plain.content_checksum_type(), hash::CHECKSUM_NONE);
        assert!(plain.content_checksum().is_none());
    }

    #[test]
    fn the_checksum_of_a_put_is_the_server_one_once_the_stream_is_read() {
        // the server computes a CRC32 once the stream is read
        let computed = hash_reader(b"abc", false);
        computed.add_server_side_checksum_hasher(hash::CHECKSUM_CRC32);
        let server = new_put_obj_reader(computed.clone());
        assert_eq!(server.content_checksum_type(), hash::CHECKSUM_CRC32);
        assert!(server.content_checksum().is_none(), "the result exists only after the stream was read");
        assert!(server.raw_server_side_checksum_result().is_none());
        read_to_end(&computed);
        let result = server.content_checksum().unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result["CRC32"], server.raw_server_side_checksum_result().unwrap().encoded);

    }

    #[test]
    fn the_checksum_a_client_sends_takes_precedence_over_the_server_one() {
        // the client sends its own: it takes precedence over the server's
        let supplied = hash_reader(b"abc", false);
        let mut headers = http::HeaderMap::new();
        headers.insert("x-amz-checksum-crc32", "AAAAAA==".parse().unwrap());
        supplied.add_checksum_no_trailer(&headers, false).unwrap();
        supplied.add_server_side_checksum_hasher(hash::CHECKSUM_CRC32);
        let client = new_put_obj_reader(supplied);
        assert_eq!(client.content_checksum_type(), hash::CHECKSUM_CRC32);
        assert_eq!(client.content_checksum().unwrap()["CRC32"], "AAAAAA==");
    }
}

// ---- IAM documents ----

mod iam_documents {
    use crate::reloc::iam::{GroupInfo, MappedPolicy, PolicyDoc, default_policy_doc, new_group_info, new_mapped_policy};
use s3lite_s3client::pkg::set;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
    use s3lite_time::Timestamp;
    use std::collections::HashMap;

    #[test]
    fn a_group_lists_the_grants_of_its_members_sorted_and_reads_them_back() {
        let first = Timestamp::from_secs_nanos(1_700_000_000, 0);
        let second = Timestamp::from_secs_nanos(1_700_000_100, 0);
        let group = GroupInfo {
            member_grants: HashMap::from([("zed".to_string(), second), ("amy".to_string(), first)]),
            members: vec!["amy".into(), "zed".into()],
            ..new_group_info(Vec::new())
        };
        let json = serde_json::to_string(&group).unwrap();
        assert!(json.find("\"amy\"").unwrap() < json.find("\"zed\"").unwrap(), "map keys are sorted like encoding/json: {json}");
        let back: GroupInfo = serde_json::from_str(&json).unwrap();
        assert_eq!(back.member_grants["amy"], first);
        assert_eq!(back.member_grants["zed"], second);
        assert_eq!(back.members, ["amy", "zed"]);

        let without = serde_json::to_string(&new_group_info(Vec::new())).unwrap();
        assert!(!without.contains("memberGrants"), "no grants, no key");
        let nulls: GroupInfo = serde_json::from_str(r#"{"memberGrants":null,"members":null}"#).unwrap();
        assert!(nulls.member_grants.is_empty() && nulls.members.is_empty(), "Go writes nil maps and slices as null");
    }

    #[test]
    fn a_policy_document_leaves_out_a_version_it_does_not_have() {
        let versioned = serde_json::to_value(default_policy_doc(Default::default())).unwrap();
        assert_eq!(versioned["Version"], 1);
        let unversioned = serde_json::to_value(PolicyDoc::default()).unwrap();
        assert!(unversioned.get("Version").is_none());
    }

    #[test]
    fn a_mapped_policy_is_a_set_of_distinct_names() {
        let set = new_mapped_policy("readonly,writeonly, ,readonly").policy_set();
        assert_eq!(set.len(), 2);
        assert!(set.contains("readonly") && set.contains("writeonly"));
        assert!(MappedPolicy::default().policy_set().is_empty());
    }
}

// ---- lifecycle and restore vocabulary ----

mod lifecycle_vocabulary {
    use crate::reloc::ilm::{
    LC_EVENT_SRC_NONE, LC_EVENT_SRC_SCANNER, LcAuditEvent, MAX_RESTORE_OBJECT_REQUEST_SIZE,
    SELECT_RESTORE_REQUEST, SelectParameters, new_lifecycle_audit_event, parse_restore_request,
};
use s3lite_s3client::pkg::tags;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_xmlio as xml;
    use s3lite_bucket_rules::internal::bucket::lifecycle;
    use s3lite_time::Timestamp;

    #[test]
    fn a_restore_request_is_read_with_its_select_parameters() {
        let xml = r#"<RestoreRequest><Type>SELECT</Type><Tier>Standard</Tier><Description>why</Description><SelectParameters><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV></InputSerialization><OutputSerialization><CSV></CSV></OutputSerialization></SelectParameters><OutputLocation><S3><BucketName>out</BucketName><Prefix>p/</Prefix></S3></OutputLocation></RestoreRequest>"#;
        let request = parse_restore_request(xml.as_bytes()).unwrap();
        assert_eq!((request.days, request.type_.as_str()), (0, SELECT_RESTORE_REQUEST));
        assert!(!request.output_location.is_blank());
        assert_eq!(request.output_location.s3.bucket_name, "out");
        let parameters = request.select_parameters.as_ref().unwrap();
        assert!(!SelectParameters::is_blank(&request.select_parameters));
        assert_eq!((parameters.expression.as_str(), parameters.expression_type.as_str()), ("select * from s3object", "sql"), "the parameters reach the select through deref, the expression type is lower-cased");
        assert!(format!("{parameters:?}").contains("select * from s3object"));

    }

    #[test]
    fn a_restore_request_without_select_parameters_or_with_a_bad_body() {
        let plain = parse_restore_request(&b"<RestoreRequest><Days>2</Days></RestoreRequest>"[..]).unwrap();
        assert!(plain.output_location.is_blank());
        assert!(SelectParameters::is_blank(&plain.select_parameters));
        assert_eq!(plain.days, 2);

        let mut too_long = b"<RestoreRequest><Days>2</Days>".to_vec();
        too_long.resize(MAX_RESTORE_OBJECT_REQUEST_SIZE as usize, b' ');
        too_long.extend_from_slice(b"</RestoreRequest>");
        assert!(parse_restore_request(&too_long).is_err(), "a body is read only up to the size limit, so its end tag is never seen");
        let broken = parse_restore_request(&b"<RestoreRequest><SelectParameters><Expression><x/></Expression></SelectParameters></RestoreRequest>"[..]);
        assert!(broken.is_err(), "select parameters of the wrong shape are refused");

        let invalid = parse_restore_request(&b"<RestoreRequest><SelectParameters><Expression></Expression><ExpressionType>NOT SQL</ExpressionType></SelectParameters></RestoreRequest>"[..]);
        assert!(invalid.is_err(), "select parameters that cannot be set up are refused");
    }

    #[test]
    fn a_lifecycle_audit_event_tells_where_it_came_from_and_what_it_did() {
        let due = Timestamp::from_secs_nanos(1_700_000_000, 0);
        let event = lifecycle::Event {
            action: lifecycle::TRANSITION_ACTION,
            rule_id: "rule".into(),
            due,
            noncurrent_days: 3,
            newer_noncurrent_versions: 2,
            storage_class: "COLD".into(),
        };
        let audit = new_lifecycle_audit_event(LC_EVENT_SRC_SCANNER, event);
        assert_eq!(audit.rule_id, "rule", "the event is reachable through deref");
        let tags = audit.tags();
        assert_eq!(tags["ilm-src"], "Scanner");
        assert_eq!(tags["ilm-action"], lifecycle::TRANSITION_ACTION.string());
        assert_eq!(tags["ilm-rule-id"], "rule");
        assert_eq!(tags["ilm-due"], "20231114T221320Z");
        assert_eq!(tags["ilm-tier"], "COLD");
        assert_eq!(tags["ilm-newer-noncurrent-versions"], "2");
        assert_eq!(tags["ilm-noncurrent-days"], "3");

        let bare = LcAuditEvent { source: LC_EVENT_SRC_NONE, event: lifecycle::Event { due: Timestamp::default(), ..Default::default() } }.tags();
        let mut names: Vec<&str> = bare.keys().map(String::as_str).collect();
        names.sort();
        assert_eq!(names, ["ilm-action", "ilm-rule-id"], "what is not set is not told");
    }
}

mod iam_revision_index {
    use crate::reloc::iam::{IamRevisionIndex, snapshot};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
    use s3lite_time::Timestamp;
    use std::time::Duration;

    const USER_PATH: &str = "config/iam/users/alice/identity.json";

    fn live(updated: &str) -> Vec<u8> {
        format!(r#"{{"updatedAt":"{updated}"}}"#).into_bytes()
    }

    fn revoked(updated: &str, before: &str) -> Vec<u8> {
        format!(r#"{{"updatedAt":"{updated}","revokedBefore":"{before}"}}"#).into_bytes()
    }

    fn deleted(updated: &str) -> Vec<u8> {
        format!(r#"{{"deleted":true,"updatedAt":"{updated}"}}"#).into_bytes()
    }

    #[test]
    fn a_floor_remembers_how_fresh_a_live_record_was_even_when_nothing_is_tracked() {
        let index = IamRevisionIndex::default();
        index.observe(USER_PATH, &deleted("2024-01-01T00:00:00Z"));
        index.observe(USER_PATH, &live("2024-03-01T00:00:00Z"));
        assert_eq!(index.count(), 0, "a newer live record ends the deletion and leaves a floor");
        index.observe(USER_PATH, &live("2024-04-01T00:00:00Z"));
        index.observe(USER_PATH, &deleted("2024-03-15T00:00:00Z"));
        assert_eq!(index.count(), 0, "the floor moved up to the newest live record: the older deletion is stale");
        index.observe(USER_PATH, &deleted("2024-05-01T00:00:00Z"));
        assert_eq!(index.count(), 1);
    }

    #[test]
    fn a_live_record_with_the_time_of_a_deletion_does_not_undelete() {
        let index = IamRevisionIndex::default();
        index.observe(USER_PATH, &deleted("2024-01-01T00:00:00Z"));
        index.observe(USER_PATH, &live("2024-01-01T00:00:00Z"));
        assert!(index.get(USER_PATH).deleted, "the deletion wins a tie");
    }

    #[test]
    fn a_newer_live_record_keeps_the_revocation_of_the_one_before() {
        let index = IamRevisionIndex::default();
        index.observe(USER_PATH, &revoked("2024-01-01T00:00:00Z", "2024-02-01T00:00:00Z"));
        index.observe(USER_PATH, &live("2024-03-01T00:00:00Z"));
        assert_eq!(index.count(), 1, "a revocation is not undone by a newer record");
    }

    #[test]
    fn a_deletion_replaces_a_revocation_that_it_follows() {
        let index = IamRevisionIndex::default();
        index.observe(USER_PATH, &revoked("2024-01-01T00:00:00Z", "2024-02-01T00:00:00Z"));
        let before = index.digest();
        index.observe(USER_PATH, &deleted("2024-01-02T00:00:00Z"));
        assert_ne!(index.digest(), before);
        let tracked = index.get(USER_PATH);
        assert!(tracked.deleted);
        assert_eq!(tracked.revoked_before, Timestamp::parse_rfc3339("2024-02-01T00:00:00Z").unwrap(), "the revocation is kept");
    }

    #[test]
    fn a_deletion_of_the_same_moment_replaces_a_revocation() {
        let index = IamRevisionIndex::default();
        index.observe(USER_PATH, &revoked("2024-01-01T00:00:00Z", "2024-02-01T00:00:00Z"));
        index.observe(USER_PATH, &deleted("2024-01-01T00:00:00Z"));
        assert!(index.get(USER_PATH).deleted, "a record that differs in being deleted is news, whatever its time");
    }

    #[test]
    fn the_snapshot_drops_the_tombstones_that_have_expired_since() {
        let index = IamRevisionIndex::default();
        let expires = (Timestamp::now() + Duration::from_millis(600)).to_rfc3339();
        index.observe(USER_PATH, format!(r#"{{"deleted":true,"updatedAt":"2024-01-01T00:00:00Z","expiresAt":"{expires}"}}"#).as_bytes());
        index.observe("config/iam/users/bob/identity.json", &deleted("2024-01-01T00:00:00Z"));
        assert_eq!(index.snapshot().len(), 2, "nothing has expired yet");
        std::thread::sleep(Duration::from_millis(900));
        let snapshot = index.snapshot();
        assert_eq!(snapshot.keys().collect::<Vec<_>>(), ["config/iam/users/bob/identity.json"]);
        assert_eq!(index.count(), 1, "the expired tombstone is gone from the index itself");
    }
}
