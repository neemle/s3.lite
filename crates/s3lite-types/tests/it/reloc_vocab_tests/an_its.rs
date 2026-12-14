use s3lite_types::reloc::locking::{LockContext, NsObjects};
use s3lite_types::reloc::misc::{ROLLBACK_ID_KEY, clean_metadata, clean_metadata_keys, extract_e_tag, get_url_scheme, kms_key_id_from_metadata, must_get_uuid, must_get_uuid_bytes, remove_standard_storage_class};
use crate::stored_constants::{HTTPS_SCHEME, HTTP_SCHEME};
use s3lite_types::reloc::replication::{ReplicationState, replication_statuses_map, version_purge_statuses_map};
use s3lite_types::reloc::usage::{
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
        (&*ERR_TIER_MISSING_CREDENTIALS, "XS3liteAdminTierMissingCredentials", 403),
        (&*ERR_TIER_BACKEND_IN_USE, "XS3liteAdminTierBackendInUse", 409),
        (&*ERR_TIER_TYPE_UNSUPPORTED, "XS3liteAdminTierTypeUnsupported", 400),
        (&*ERR_TIER_BACKEND_NOT_EMPTY, "XS3liteAdminTierBackendNotEmpty", 400),
        (&*ERR_TIER_INVALID_CONFIG, "XS3liteAdminTierInvalidConfig", 400),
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
