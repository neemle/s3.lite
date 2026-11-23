//! Behaviour of the hand written logic of the vocabulary types: the IAM store paths and documents, the revision index.
use crate::reloc::iam::{
    GroupInfo, IamRevision, IamRevisionIndex, MappedPolicyMap, PolicyDoc, REG_USER, STATUS_ENABLED,
    STS_USER, SVC_USER, UNKNOWN_IAM_USER_TYPE, default_policy_doc, get_group_info_path,
    get_mapped_policy_path, get_policy_doc_path, get_user_identity_path, iam_mapping_parent_path,
    mapped_policies_to_map, new_group_info, new_mapped_policy, new_policy_doc, new_user_identity,
};
use s3lite_policy::domain::policy;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_time::Timestamp;

fn at(text: &str) -> Timestamp {
    Timestamp::parse_rfc3339(text).unwrap()
}

#[test]
fn iam_store_paths_follow_the_user_kind() {
    let paths = [
        (get_user_identity_path("alice", REG_USER), "config/iam/users/alice/identity.json"),
        (get_user_identity_path("alice", SVC_USER), "config/iam/service-accounts/alice/identity.json"),
        (get_user_identity_path("alice", STS_USER), "config/iam/sts/alice/identity.json"),
        (get_user_identity_path("alice", UNKNOWN_IAM_USER_TYPE), "config/iam/users/alice/identity.json"),
        (get_group_info_path("staff"), "config/iam/groups/staff/members.json"),
        (get_policy_doc_path("readonly"), "config/iam/policies/readonly/policy.json"),
        (get_mapped_policy_path("alice", REG_USER, false), "config/iam/policydb/users/alice.json"),
        (get_mapped_policy_path("alice", STS_USER, false), "config/iam/policydb/sts-users/alice.json"),
        (get_mapped_policy_path("alice", SVC_USER, false), "config/iam/policydb/service-accounts/alice.json"),
        (get_mapped_policy_path("staff", REG_USER, true), "config/iam/policydb/groups/staff.json"),
    ];
    for (actual, expected) in paths {
        assert_eq!(actual, expected);
    }
}

#[test]
fn a_mapping_belongs_to_the_identity_or_group_it_names() {
    assert_eq!(iam_mapping_parent_path("config/iam/policydb/users/alice.json"), "config/iam/users/alice/identity.json");
    assert_eq!(iam_mapping_parent_path("config/iam/policydb/sts-users/alice.json"), "config/iam/users/alice/identity.json");
    assert_eq!(iam_mapping_parent_path("config/iam/policydb/service-accounts/svc.json"), "config/iam/service-accounts/svc/identity.json");
    assert_eq!(iam_mapping_parent_path("config/iam/policydb/groups/staff.json"), "config/iam/groups/staff/members.json");
    assert_eq!(iam_mapping_parent_path("config/iam/policydb/other/x.json"), "");
    assert_eq!(iam_mapping_parent_path("no-slash"), "");
}

#[test]
fn a_mapped_policy_is_a_comma_separated_set() {
    let mapped = new_mapped_policy("readonly, writeonly,,readonly");
    assert_eq!(mapped.version, 1);
    assert_eq!(mapped.to_slice(), vec!["readonly", " writeonly", "readonly"]);
    assert_eq!(new_mapped_policy("").to_slice(), Vec::<String>::new());
    let map = MappedPolicyMap::new();
    map.insert("alice".into(), new_mapped_policy("readonly"));
    assert_eq!(mapped_policies_to_map(&map)["alice"].policies, "readonly");
}

#[test]
fn new_documents_start_at_version_one() {
    assert_eq!(new_user_identity(Default::default()).version, 1);
    let group = new_group_info(vec!["alice".into()]);
    assert_eq!((group.version, group.status.as_str(), group.members.len()), (1, STATUS_ENABLED, 1));
}

#[test]
fn a_group_document_with_null_members_has_none() {
    let group: GroupInfo = serde_json::from_str(r#"{"members":null,"memberGrants":null}"#).unwrap();
    assert!(group.members.is_empty() && group.member_grants.is_empty());
    let group: GroupInfo = serde_json::from_str(r#"{"members":["a"],"memberGrants":{"a":"2024-01-01T00:00:00Z"}}"#).unwrap();
    assert_eq!(group.members, vec!["a"]);
    let text = serde_json::to_string(&group).unwrap();
    assert!(text.contains(r#""memberGrants":{"a":"#), "{text}");
}

#[test]
fn a_policy_document_reads_both_stored_formats_and_rejects_garbage() {
    let policy = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::bucket/*"]}]}"#;
    let mut document = PolicyDoc::default();
    document.parse_json(format!(r#"{{"Version":1,"Policy":{policy},"CreateDate":"2024-01-01T00:00:00Z","UpdateDate":"2024-01-02T00:00:00Z"}}"#).as_bytes()).unwrap();
    assert_eq!(document.version, 1);
    assert_eq!(document.update_date, at("2024-01-02T00:00:00Z"));

    let mut legacy = PolicyDoc::default();
    legacy.parse_json(policy.as_bytes()).unwrap();
    assert_eq!(legacy.version, 0, "the old format carries the policy only");

    let mut broken = PolicyDoc::default();
    assert!(broken.parse_json(b"{not json").is_err());
}

#[test]
fn updating_a_policy_document_keeps_its_creation_date() {
    let mut document = new_policy_doc(Default::default());
    let created = document.create_date.clone();
    document.update(Default::default());
    assert_eq!(document.create_date, created);
    assert!(!document.update_date.is_before(created));
    let mut fresh = default_policy_doc(Default::default());
    assert!(fresh.create_date.is_zero());
    fresh.update(Default::default());
    assert!(!fresh.create_date.is_zero(), "the first update stamps the creation date");
    assert_eq!(default_policy_doc(Default::default()).version, 1);
}

const USER_PATH: &str = "config/iam/users/alice/identity.json";

fn deleted_at(stamp: &str) -> Vec<u8> {
    format!(r#"{{"deleted":true,"updatedAt":"{stamp}"}}"#).into_bytes()
}

#[test]
fn the_revision_index_tracks_deletions_and_revocations_only() {
    let index = IamRevisionIndex::default();
    index.observe("elsewhere/users/alice/identity.json", &deleted_at("2024-01-01T00:00:00Z"));
    index.observe(USER_PATH, b"{not json");
    index.observe(USER_PATH, br#"{"updatedAt":"2024-01-01T00:00:00Z"}"#);
    assert_eq!(index.count(), 0, "a live, never revoked record is not tracked");
}

#[test]
fn the_revision_index_keeps_a_deletion_until_a_newer_record_replaces_it() {
    let index = IamRevisionIndex::default();
    let before = index.digest();
    index.observe(USER_PATH, &deleted_at("2024-01-01T00:00:00Z"));
    assert_eq!(index.count(), 1);
    assert_ne!(index.digest(), before);
    assert!(index.get(USER_PATH).deleted);
    assert!(index.parent_revision("alice").deleted);
    assert!(!index.parent_revision("bob").deleted);
    assert!(index.snapshot().contains_key(USER_PATH));

    let unchanged = index.digest();
    index.observe(USER_PATH, &deleted_at("2024-01-01T00:00:00Z"));
    assert_eq!(index.digest(), unchanged, "the same observation changes nothing");
    index.observe(USER_PATH, &deleted_at("2023-01-01T00:00:00Z"));
    assert_eq!(index.get(USER_PATH).updated_at, at("2024-01-01T00:00:00Z"), "an older observation does not roll back");
}

#[test]
fn the_revision_index_undeletes_only_for_a_newer_live_record() {
    let index = IamRevisionIndex::default();
    index.observe(USER_PATH, &deleted_at("2024-01-01T00:00:00Z"));
    index.observe(USER_PATH, br#"{"updatedAt":"2023-06-01T00:00:00Z"}"#);
    assert!(index.get(USER_PATH).deleted, "a stale live record does not undelete");
    index.observe(USER_PATH, br#"{"updatedAt":"2025-01-01T00:00:00Z"}"#);
    assert_eq!(index.count(), 0, "a newer live record undeletes it");
    index.observe(USER_PATH, &deleted_at("2024-06-01T00:00:00Z"));
    assert_eq!(index.count(), 0, "the floor of the newer live record keeps an older deletion out");

    index.observe(USER_PATH, &deleted_at("2026-01-01T00:00:00Z"));
    assert_eq!(index.count(), 1);
    index.forget(USER_PATH);
    assert_eq!((index.count(), index.parent_revision("alice").deleted), (0, false));
}

#[test]
fn a_revoked_user_keeps_its_revocation_across_older_records() {
    let index = IamRevisionIndex::default();
    index.observe(USER_PATH, br#"{"updatedAt":"2024-01-01T00:00:00Z","revokedBefore":"2024-03-01T00:00:00Z"}"#);
    assert_eq!(index.count(), 1);
    assert_eq!(index.parent_revision("alice").revoked_before, at("2024-03-01T00:00:00Z"));
    index.observe(USER_PATH, br#"{"updatedAt":"2024-02-01T00:00:00Z","revokedBefore":"2024-02-15T00:00:00Z"}"#);
    assert_eq!(index.parent_revision("alice").revoked_before, at("2024-03-01T00:00:00Z"), "the later revocation stays");
}

#[test]
fn an_expired_tombstone_is_dropped() {
    let index = IamRevisionIndex::default();
    index.observe(USER_PATH, br#"{"deleted":true,"updatedAt":"2024-01-01T00:00:00Z","expiresAt":"2024-02-01T00:00:00Z"}"#);
    assert_eq!(index.count(), 0, "already expired on arrival");

    index.observe(USER_PATH, br#"{"deleted":true,"updatedAt":"2024-01-01T00:00:00Z","expiresAt":"2999-01-01T00:00:00Z"}"#);
    assert_eq!(index.count(), 1);
    assert!(index.snapshot().contains_key(USER_PATH));
}

#[test]
fn a_mapping_is_allowed_while_its_identity_and_itself_are_live() {
    let index = IamRevisionIndex::default();
    let mapping_path = "config/iam/policydb/users/alice.json";
    let mut mapping = new_mapped_policy("readonly");
    assert!(index.mapping_allowed(mapping_path, &mapping));

    mapping.deleted = true;
    assert!(!index.mapping_allowed(mapping_path, &mapping), "a deleted mapping");
    mapping.deleted = false;

    index.observe(mapping_path, &deleted_at("2024-01-01T00:00:00Z"));
    assert!(!index.mapping_allowed(mapping_path, &mapping), "the mapping record is a tombstone");
    index.forget(mapping_path);

    index.observe(USER_PATH, &deleted_at("2024-01-01T00:00:00Z"));
    assert!(!index.mapping_allowed(mapping_path, &mapping), "the identity is deleted");
    index.forget(USER_PATH);

    index.observe(USER_PATH, br#"{"updatedAt":"2024-01-01T00:00:00Z","revokedBefore":"2999-01-01T00:00:00Z"}"#);
    assert!(!index.mapping_allowed(mapping_path, &mapping), "the mapping predates the revocation");
    mapping.updated_at = at("3000-01-01T00:00:00Z");
    assert!(index.mapping_allowed(mapping_path, &mapping), "a mapping made after the revocation is fine");
}

#[test]
fn a_revision_is_as_new_as_its_newer_date() {
    let revision: IamRevision = serde_json::from_str(r#"{"updatedAt":"2024-01-01T00:00:00Z","UpdateDate":"2024-05-01T00:00:00Z"}"#).unwrap();
    assert_eq!(revision.timestamp(), at("2024-05-01T00:00:00Z"));
    let revision: IamRevision = serde_json::from_str(r#"{"updatedAt":"2024-06-01T00:00:00Z","UpdateDate":"2024-05-01T00:00:00Z"}"#).unwrap();
    assert_eq!(revision.timestamp(), at("2024-06-01T00:00:00Z"));
}

// ---- lifecycle and restore vocabulary ----

use crate::reloc::ilm::{
    LcEventSrc, completed_restore_obj, is_restored_object_on_disk, ongoing_restore_obj,
    parse_restore_obj_status, parse_restore_request,
};

#[test]
fn a_lifecycle_event_source_has_a_name_or_its_number() {
    let names: Vec<String> = (0..=10).map(|number| LcEventSrc(number).string()).collect();
    assert_eq!(
        names,
        ["None", "Heal", "Scanner", "Decom", "Rebal", "s3HeadObject", "s3GetObject", "s3ListObjects", "s3PutObject", "s3CopyObject", "s3CompleteMultipartUpload"]
    );
    assert_eq!(LcEventSrc(11).string(), "lcEventSrc(11)");
}

#[test]
fn a_restore_status_is_ongoing_or_completed_with_an_expiry() {
    assert_eq!(ongoing_restore_obj().string(), "ongoing-request=\"true\"");
    assert_eq!(ongoing_restore_obj().expiry().1, false);
    let expiry = at("2024-01-02T03:04:05Z");
    let completed = completed_restore_obj(expiry);
    assert_eq!(completed.string(), "ongoing-request=\"false\", expiry-date=\"Tue, 02 Jan 2024 03:04:05 GMT\"");
    assert_eq!(completed.expiry(), (expiry, true));
}

#[test]
fn a_restore_header_round_trips_and_malformed_ones_are_rejected() {
    let header = completed_restore_obj(at("2024-01-02T03:04:05Z")).string();
    let parsed = parse_restore_obj_status(&header).unwrap();
    assert_eq!(parsed.expiry(), (at("2024-01-02T03:04:05Z"), true));
    assert!(parse_restore_obj_status("ongoing-request=\"true\"").unwrap().ongoing());
    assert!(parse_restore_obj_status("ongoing-request=true").unwrap().ongoing(), "the unquoted form is still read");
    assert!(!parse_restore_obj_status("ongoing-request=false, expiry-date=\"Tue, 02 Jan 2024 03:04:05 GMT\"").unwrap().ongoing());
    for malformed in [
        "",
        "ongoing-request",
        "restore=\"true\"",
        "ongoing-request=maybe",
        "ongoing-request=\"true\", expiry-date=\"x\"",
        "ongoing-request=\"false\"",
        "ongoing-request=\"false\", expiry-date",
        "ongoing-request=\"false\", expires=\"Tue, 02 Jan 2024 03:04:05 GMT\"",
        "ongoing-request=\"false\", expiry-date=\"not a date\"",
    ] {
        assert_eq!(parse_restore_obj_status(malformed).unwrap_err().to_string(), "x-amz-restore header malformed", "{malformed:?}");
    }
}

#[test]
fn a_restored_object_is_on_disk_until_its_expiry() {
    assert!(!ongoing_restore_obj().on_disk());
    assert!(!completed_restore_obj(at("2001-01-01T00:00:00Z")).on_disk());
    assert!(completed_restore_obj(at("2999-01-01T00:00:00Z")).on_disk());
    let metadata = |value: &str| std::collections::HashMap::from([(s3lite_http::internal::http::AMZ_RESTORE.to_string(), value.to_string())]);
    assert!(is_restored_object_on_disk(&metadata("ongoing-request=\"false\", expiry-date=\"Fri, 01 Jan 2100 00:00:00 GMT\"")));
    assert!(!is_restored_object_on_disk(&metadata("ongoing-request=\"true\"")));
    assert!(!is_restored_object_on_disk(&metadata("garbage")));
    assert!(!is_restored_object_on_disk(&std::collections::HashMap::new()));
}

#[test]
fn a_restore_request_is_read_from_xml() {
    let request = parse_restore_request(&b"<RestoreRequest><Days>3</Days><Tier>Standard</Tier></RestoreRequest>"[..]).unwrap();
    assert_eq!((request.days, request.tier.as_str()), (3, "Standard"));
    assert!(parse_restore_request(&b"not xml"[..]).is_err());
}

// ---- replication decisions and statuses ----

mod replication_logic {
    use crate::reloc::replication::{
    ReplicateDecision, ReplicateTargetDecision, ReplicationState, ResyncDecision,
    ResyncTargetDecision, VersionPurgeStatusType, equals, get_composite_replication_status,
    get_composite_version_purge_status, new_replicate_target_decision, replication_statuses_map,
    version_purge_statuses_map,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
    use s3lite_bucket_rules::internal::bucket::replication as status;
    use s3lite_time::Timestamp;
    use std::collections::HashMap;

    fn decision(arn: &str, replicate: bool, synchronous: bool) -> ReplicateTargetDecision {
        new_replicate_target_decision(arn, replicate, synchronous)
    }

    #[test]
    fn header_names_match_whatever_the_case() {
        assert!(equals("X-Amz-Meta-Key", &["other", "x-amz-meta-key"]));
        assert!(!equals("x", &["y", "z"]));
        assert!(!equals("x", &[]));
    }

    #[test]
    fn a_replication_decision_names_the_targets_that_replicate() {
        let mut decisions = ReplicateDecision::default();
        assert!(!decisions.replicate_any());
        assert!(!decisions.synchronous());
        assert_eq!(decisions.string(), "");
        assert_eq!(decisions.pending_status(), "");
        decisions.set(decision("arn:one", false, false));
        assert!(!decisions.replicate_any());
        assert!(!decisions.synchronous());
        assert_eq!(decisions.pending_status(), "", "a target that does not replicate is not pending");
    }

    #[test]
    fn a_replication_decision_is_synchronous_when_one_target_is() {
        let mut decisions = ReplicateDecision::default();
        decisions.set(decision("arn:one", false, false));
        decisions.set(decision("arn:two", true, false));
        assert!(decisions.replicate_any());
        assert!(!decisions.synchronous());
        decisions.set(decision("arn:three", true, true));
        assert!(decisions.synchronous());
        assert_eq!(decisions.targets_map.len(), 3);
        assert_eq!(decisions.targets_map["arn:two"].string(), "true;false;arn:two;");
        assert!(decisions.string().contains("arn:three=true;true;arn:three;"));
        assert!(decisions.pending_status().contains("arn:two=PENDING;"));
    }

    #[test]
    fn a_resync_decision_asks_per_target() {
        let none = ResyncDecision::default();
        assert!(none.empty());
        assert!(!none.must_resync());
        assert!(!none.must_resync_target("arn"));
        let mut targets = HashMap::new();
        targets.insert("arn:yes".to_string(), ResyncTargetDecision { replicate: true, ..Default::default() });
        targets.insert("arn:no".to_string(), ResyncTargetDecision::default());
        let some = ResyncDecision { targets: Some(targets) };
        assert!(!some.empty());
        assert!(some.must_resync());
        assert!(some.must_resync_target("arn:yes"));
        assert!(!some.must_resync_target("arn:no"));
        assert!(!some.must_resync_target("arn:unknown"));
        assert!(!ResyncDecision { targets: Some(HashMap::new()) }.must_resync());
    }

    #[test]
    fn statuses_are_read_from_the_internal_text() {
        let map = replication_statuses_map("arn:one=COMPLETED;arn:two=PENDING;");
        assert_eq!(map.len(), 2);
        assert_eq!(map["arn:one"].0, "COMPLETED");
        assert_eq!(map["arn:two"].0, "PENDING");
        assert!(replication_statuses_map("").is_empty());
        let purge = version_purge_statuses_map("arn:one=COMPLETE;");
        assert_eq!(purge["arn:one"].0, "COMPLETE");
        assert!(version_purge_statuses_map("no pairs here").is_empty());
    }

    #[test]
    fn the_overall_status_is_failed_pending_or_completed() {
        let of = |pairs: &[(&str, &str)]| -> HashMap<String, status::StatusType> {
            pairs.iter().map(|(arn, value)| (arn.to_string(), status::StatusType(value.to_string()))).collect()
        };
        assert_eq!(get_composite_replication_status(&HashMap::new()).0, "");
        assert_eq!(get_composite_replication_status(&of(&[("a", "COMPLETED"), ("b", "COMPLETED")])), *status::COMPLETED);
        assert_eq!(get_composite_replication_status(&of(&[("a", "COMPLETED"), ("b", "PENDING")])), *status::PENDING);
        assert_eq!(get_composite_replication_status(&of(&[("a", "COMPLETED"), ("b", "FAILED")])), *status::FAILED);

        let purge = |pairs: &[(&str, &str)]| -> HashMap<String, VersionPurgeStatusType> {
            pairs.iter().map(|(arn, value)| (arn.to_string(), status::VersionPurgeStatusType(value.to_string()))).collect()
        };
        assert_eq!(get_composite_version_purge_status(&HashMap::new()).0, "");
        assert_eq!(get_composite_version_purge_status(&purge(&[("a", "COMPLETE")])), *status::VERSION_PURGE_COMPLETE);
        assert_eq!(get_composite_version_purge_status(&purge(&[("a", "COMPLETE"), ("b", "PENDING")])), *status::VERSION_PURGE_PENDING);
        assert_eq!(get_composite_version_purge_status(&purge(&[("a", "FAILED"), ("b", "COMPLETE")])), *status::VERSION_PURGE_FAILED);
    }

    #[test]
    fn the_status_of_an_object_comes_from_its_targets_or_its_replica_mark() {
        let mut state = ReplicationState::default();
        assert_eq!(state.composite_replication_status().0, "");
        state.replica_status = status::StatusType("REPLICA".into());
        assert_eq!(state.composite_replication_status().0, "REPLICA", "no replication activity: the replica status");

        state.replication_status_internal = "COMPLETED".into();
        assert_eq!(state.composite_replication_status(), *status::COMPLETED, "the legacy single status");

        state.replication_status_internal = "arn:one=COMPLETED;".into();
        state.targets.insert("arn:one".into(), status::COMPLETED.clone());
        assert_eq!(state.composite_replication_status(), *status::COMPLETED, "no replica mark");
        state.replica_time_stamp = Timestamp::from_secs_nanos(2_000, 0);
        state.replication_time_stamp = Timestamp::from_secs_nanos(1_000, 0);
        assert_eq!(state.composite_replication_status().0, "REPLICA", "the replica mark is newer than the replication");
        state.replication_time_stamp = Timestamp::from_secs_nanos(3_000, 0);
        assert_eq!(state.composite_replication_status(), *status::COMPLETED);
        state.replica_time_stamp = Timestamp::epoch();
        assert_eq!(state.composite_replication_status(), *status::COMPLETED, "the epoch is no replica mark");
        state.targets.insert("arn:two".into(), status::PENDING.clone());
        state.replica_time_stamp = Timestamp::from_secs_nanos(9_000, 0);
        assert_eq!(state.composite_replication_status(), *status::PENDING, "only a fully completed object turns into a replica");
    }

    #[test]
    fn the_purge_status_of_an_object_comes_from_its_targets_or_its_legacy_value() {
        let mut state = ReplicationState::default();
        assert_eq!(state.composite_version_purge_status().0, "");
        state.version_purge_status_internal = "PENDING".into();
        assert_eq!(state.composite_version_purge_status(), *status::VERSION_PURGE_PENDING);
        state.version_purge_status_internal = "COMPLETE".into();
        assert_eq!(state.composite_version_purge_status(), *status::VERSION_PURGE_COMPLETE);
        state.version_purge_status_internal = "FAILED".into();
        assert_eq!(state.composite_version_purge_status(), *status::VERSION_PURGE_FAILED);
        state.version_purge_status_internal = "arn:one=COMPLETE;".into();
        state.purge_targets.insert("arn:one".into(), status::VERSION_PURGE_COMPLETE.clone());
        assert_eq!(state.composite_version_purge_status(), *status::VERSION_PURGE_COMPLETE);
    }
}

// ---- xl.meta: a version chain written, loaded, listed and edited ----

mod xl_meta_logic {
    use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::xl_storage_format_v1::{ChecksumInfo, ErasureInfo, ObjectPartInfo};
use crate::cmd::xl_storage_format_v2::{FileInfoRequest, XlMetaV2};
use crate::reloc::erasure::HIGHWAY_HASH256_S;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
    use s3lite_time::Timestamp;
    use std::collections::HashMap;

    const OLD_VERSION: &str = "11111111-1111-4111-8111-111111111111";
    const NEW_VERSION: &str = "33333333-3333-4333-8333-333333333333";
    const MARKER_VERSION: &str = "55555555-5555-4555-8555-555555555555";
    const OLD_DIR: &str = "22222222-2222-4222-8222-222222222222";
    const NEW_DIR: &str = "44444444-4444-4444-8444-444444444444";

    fn object(version: &str, data_dir: &str, seconds: i64) -> FileInfo {
        FileInfo {
            volume: "bucket".into(),
            name: "object".into(),
            version_id: version.into(),
            data_dir: data_dir.into(),
            mod_time: Timestamp::from_secs_nanos(seconds, 0),
            size: 10,
            metadata: HashMap::from([("etag".to_string(), "abc".to_string())]),
            parts: vec![ObjectPartInfo { number: 1, size: 10, actual_size: 10, mod_time: Timestamp::from_secs_nanos(seconds, 0), ..Default::default() }],
            erasure: ErasureInfo {
                algorithm: "ReedSolomon".into(),
                data_blocks: 2,
                parity_blocks: 2,
                block_size: 1 << 20,
                index: 1,
                distribution: vec![1, 2, 3, 4],
                checksums: vec![ChecksumInfo { part_number: 1, algorithm: HIGHWAY_HASH256_S, hash: Vec::new() }],
            },
            ..Default::default()
        }
    }

    fn request(version: &str) -> FileInfoRequest<'_> {
        FileInfoRequest { volume: "bucket", path: "object", version_id: version, incl_free_vers: false, all_parts: true }
    }

    fn reload(meta: &XlMetaV2) -> XlMetaV2 {
        let bytes = meta.append_to(Vec::new()).unwrap();
        let mut loaded = XlMetaV2::default();
        loaded.load(&bytes).unwrap();
        loaded
    }

    #[test]
    fn a_version_chain_survives_a_write_and_a_load() {
        let mut meta = XlMetaV2::default();
        meta.add_version(object(OLD_VERSION, OLD_DIR, 1_000)).unwrap();
        meta.add_version(object(NEW_VERSION, NEW_DIR, 2_000)).unwrap();
        let loaded = reload(&meta);

        let versions = loaded.list_versions("bucket", "object", true).unwrap();
        assert_eq!(versions.len(), 2);
        assert_eq!(versions[0].version_id, NEW_VERSION, "the newest version comes first");
        assert!(versions[0].is_latest);
        assert!(!versions[1].is_latest);
        assert_eq!(versions[1].successor_mod_time, versions[0].mod_time);
        assert_eq!(versions[0].num_versions, 2);

        assert_eq!(loaded.to_file_info_for(&request("")).unwrap().version_id, NEW_VERSION);
        let old = loaded.to_file_info_for(&request(OLD_VERSION)).unwrap();
        assert_eq!((old.version_id.as_str(), old.data_dir.as_str(), old.size), (OLD_VERSION, OLD_DIR, 10));
        assert_eq!(old.metadata["etag"], "abc");
    }

    #[test]
    fn a_version_that_is_not_there_is_an_error() {
        let mut meta = XlMetaV2::default();
        meta.add_version(object(OLD_VERSION, OLD_DIR, 1_000)).unwrap();
        let loaded = reload(&meta);
        assert!(loaded.to_file_info_for(&request("99999999-9999-4999-8999-999999999999")).is_err(), "an unknown version");
        assert!(loaded.to_file_info_for(&request("not a uuid")).is_err());
    }

    #[test]
    fn the_data_directories_of_a_version_chain_are_told_apart() {
        let mut meta = XlMetaV2::default();
        meta.add_version(object(OLD_VERSION, OLD_DIR, 1_000)).unwrap();
        meta.add_version(object(NEW_VERSION, NEW_DIR, 2_000)).unwrap();
        let loaded = reload(&meta);
        assert_eq!(loaded.shared_data_dir_count_str(OLD_VERSION, OLD_DIR), 0, "no other version uses the directory of the old one");
        assert_eq!(loaded.shared_data_dir_count_str(NEW_VERSION, OLD_DIR), 1, "the old version uses it besides the new one");
        assert_eq!(loaded.shared_data_dir_count_str("not a uuid", OLD_DIR), 0);
        assert_eq!(loaded.shared_data_dir_count_str(OLD_VERSION, "not a uuid"), 0);
        assert_eq!(loaded.shared_data_dir_count_str("null", OLD_DIR), 1, "the null version is the one without an id");
        let dirs = loaded.get_data_dirs().unwrap();
        assert_eq!(dirs.len(), 4, "the data directory and the inline key of each version");
        assert!(dirs.iter().any(|dir| dir == OLD_DIR));
        assert!(dirs.iter().any(|dir| dir == NEW_DIR));
        assert!(!loaded.is_latest_delete_marker());
    }

    #[test]
    fn adding_a_version_twice_replaces_it() {
        let mut meta = XlMetaV2::default();
        meta.add_version(object(OLD_VERSION, OLD_DIR, 1_000)).unwrap();
        meta.add_version(object(OLD_VERSION, NEW_DIR, 1_500)).unwrap();
        let versions = reload(&meta).list_versions("bucket", "object", false).unwrap();
        assert_eq!(versions.len(), 1);
        assert_eq!(versions[0].data_dir, NEW_DIR);
    }

    #[test]
    fn an_object_without_a_version_id_is_the_null_version() {
        let mut meta = XlMetaV2::default();
        meta.add_version(object("", OLD_DIR, 1_000)).unwrap();
        let versions = reload(&meta).list_versions("bucket", "object", false).unwrap();
        assert_eq!(versions.len(), 1);
        assert_eq!(versions[0].version_id, "");
    }

    #[test]
    fn a_delete_marker_hides_the_object_until_it_is_deleted() {
        let mut meta = XlMetaV2::default();
        meta.add_version(object(OLD_VERSION, OLD_DIR, 1_000)).unwrap();
        let marker = FileInfo { deleted: true, ..object(MARKER_VERSION, "", 3_000) };
        meta.add_version(marker.clone()).unwrap();
        let loaded = reload(&meta);
        assert!(loaded.is_latest_delete_marker());
        assert!(loaded.to_file_info_for(&request("")).unwrap().deleted);
        assert_eq!(loaded.latest_modtime(), Timestamp::from_secs_nanos(3_000, 0));

        let mut edited = loaded;
        edited.delete_version(marker).unwrap();
        assert!(!edited.is_latest_delete_marker());
        assert_eq!(edited.to_file_info_for(&request("")).unwrap().version_id, OLD_VERSION);
    }

    #[test]
    fn the_metadata_of_a_version_is_updated_in_place_but_not_for_a_delete_marker() {
        let mut meta = XlMetaV2::default();
        meta.add_version(object(OLD_VERSION, OLD_DIR, 1_000)).unwrap();
        meta.add_version(FileInfo { deleted: true, ..object(MARKER_VERSION, "", 3_000) }).unwrap();
        let mut update = object(OLD_VERSION, OLD_DIR, 1_000);
        update.metadata = HashMap::from([("etag".to_string(), "changed".to_string())]);
        meta.update_object_version(update).unwrap();
        assert_eq!(meta.to_file_info_for(&request(OLD_VERSION)).unwrap().metadata["etag"], "changed");

        assert!(meta.update_object_version(object(MARKER_VERSION, "", 3_000)).is_err(), "a delete marker has no object metadata");
        assert!(meta.update_object_version(object(NEW_VERSION, NEW_DIR, 2_000)).is_err(), "an unknown version");
    }

    #[test]
    fn metadata_that_cannot_give_a_shard_size_is_not_written() {
        let mut broken = object(OLD_VERSION, OLD_DIR, 1_000);
        broken.parts[0].size = -1;
        assert!(XlMetaV2::default().add_version(broken).is_err());
    }

    #[test]
    fn bytes_that_are_not_xl_meta_do_not_load() {
        assert!(XlMetaV2::default().load(b"not an xl.meta").is_err());
        assert!(XlMetaV2::default().load(&[]).is_err());
    }
}

// ---- erasure vocabulary: placement, bitrot algorithms, multipart ids, internal replication metadata ----

mod erasure_logic {
    use anyhow::anyhow;
use crate::cmd::httprange::HTTPRangeSpecMethods;
use crate::cmd::storage_datatypes::{
    CHECK_PART_DISK_NOT_FOUND, CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND,
    CHECK_PART_SUCCESS, CHECK_PART_UNKNOWN, CHECK_PART_VOLUME_NOT_FOUND,
};
use crate::cmd::storage_errors::StorageError;
use crate::reloc::erasure::{
    BLAKE2B512, BitrotAlgorithm, DEFAULT_BITROT_ALGORITHM, HIGHWAY_HASH256, HIGHWAY_HASH256_S,
    HealthResult, HealthResultESHealth, SHA256, VERSION_PURGE_STATUS_KEY,
    bitrot_algorithm_from_string, bitrot_shard_file_size, conv_part_err_to_int, hash_order,
    multipart_marker_time, multipart_upload_time, new_bitrot_verifier,
    parse_internal_replication_state,
};
use s3lite_hash::internal::hash;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
        use std::collections::HashMap;

    #[test]
    fn the_distribution_of_a_key_is_a_rotation_of_one_to_cardinality() {
        assert!(hash_order("object", 0).is_empty());
        assert!(hash_order("object", -3).is_empty());
        for cardinality in [1usize, 4, 16] {
            let order = hash_order("bucket/object", cardinality as i64);
            let mut sorted = order.clone();
            sorted.sort_unstable();
            assert_eq!(sorted, (1..=cardinality).collect::<Vec<_>>());
            for pair in order.windows(2) {
                assert_eq!(pair[1], pair[0] % cardinality + 1, "consecutive drives follow each other");
            }
        }
        assert_eq!(hash_order("same", 8), hash_order("same", 8));
    }

    #[test]
    fn a_health_result_lists_the_sets() {
        let mut result = HealthResult::default();
        assert_eq!(result.string(), "");
        result.es_health = vec![
            HealthResultESHealth { pool_id: 0, set_id: 1, healthy: true, ..Default::default() },
            HealthResultESHealth { pool_id: 2, set_id: 3, healthy: false, ..Default::default() },
        ];
        // the separator follows every set but the first (as the reference does): the sets run together
        assert_eq!(result.string(), "(Pool: 0 Set: 1 Healthy: true)(Pool: 2 Set: 3 Healthy: false) | ");
    }

    const UPLOAD: &str = "9f1c6e0e-3b52-4f4e-8c57-0a0f6b0d2b11";

    #[test]
    fn a_multipart_upload_id_carries_its_creation_time() {
        let id = format!("{UPLOAD}x1700000000123456789");
        assert_eq!(multipart_upload_time(&id).unwrap().unix_nanos(), 1_700_000_000_123_456_789);
        for malformed in [
            UPLOAD.to_string(),
            format!("{UPLOAD}y1700000000123456789"),
            format!("not-a-uuid-not-a-uuid-not-a-uuid-xx{}", "x1"),
            format!("{UPLOAD}x0"),
            format!("{UPLOAD}x-5"),
            format!("{UPLOAD}x0123"),
            format!("{UPLOAD}xabc"),
            format!("{}\u{e9}x1700000000123456789", &UPLOAD[..35]),
        ] {
            assert!(multipart_upload_time(&malformed).is_none(), "{malformed:?}");
        }
    }

    #[test]
    fn a_continuation_marker_wraps_the_upload_id_in_url_safe_base64() {
        use base64::Engine;
        let marker = |text: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(text);
        let id = format!("{UPLOAD}x1700000000123456789");
        assert_eq!(multipart_marker_time(&marker(&format!("object.{id}"))).unwrap().unix_nanos(), 1_700_000_000_123_456_789);
        assert!(multipart_marker_time(&marker("no dot here")).is_none());
        assert!(multipart_marker_time(&marker("object.garbage")).is_none());
        assert!(multipart_marker_time("***").is_none());
    }

    #[test]
    fn the_internal_replication_state_is_read_from_the_reserved_metadata() {
        let prefix = crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
        let map: HashMap<String, String> = [
            (format!("{prefix}replica-status"), "REPLICA".to_string()),
            (format!("{prefix}replica-timestamp"), "2024-01-02T03:04:05Z".to_string()),
            (format!("{prefix}replication-status"), "arn:one=COMPLETED;arn:two=PENDING;".to_string()),
            (VERSION_PURGE_STATUS_KEY.to_string(), "arn:one=COMPLETE;".to_string()),
            (format!("{prefix}replication-reset-arn:one"), "reset-id;2024-01-01".to_string()),
            ("x-amz-meta-other".to_string(), "ignored".to_string()),
        ]
        .into_iter()
        .collect();
        let state = parse_internal_replication_state(&map);
        assert_eq!(state.replica_status.0, "REPLICA");
        assert!(!state.replica_time_stamp.is_zero());
        assert_eq!(state.replication_status_internal, "arn:one=COMPLETED;arn:two=PENDING;");
        assert_eq!(state.targets.len(), 2);
        assert_eq!(state.version_purge_status_internal, "arn:one=COMPLETE;");
        assert_eq!(state.purge_targets.len(), 1);
        assert_eq!(state.reset_statuses_map.len(), 1);

        let replication_time = HashMap::from([(format!("{prefix}replication-timestamp"), "2024-01-02T03:04:05Z".to_string())]);
        assert!(!parse_internal_replication_state(&replication_time).replica_time_stamp.is_zero());
        assert!(parse_internal_replication_state(&HashMap::new()).replication_status_internal.is_empty());
    }

    #[test]
    fn the_bitrot_algorithms_hash_name_and_size_their_shards() {
        let mut sha = SHA256.new();
        sha.write_from(b"abc").unwrap();
        assert_eq!(hex::encode(sha.sum(&[])), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!((sha.size(), sha.block_size()), (32, 64));
        sha.reset();
        assert_eq!(hex::encode(sha.sum(&[])), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha.sum(b"prefix").len(), 6 + 32, "the sum is appended to what is given");

        assert_eq!((BLAKE2B512.new().size(), BLAKE2B512.new().block_size()), (64, 128));
    }

    #[test]
    fn the_highway_hashes_are_deterministic_and_stream() {
        for algorithm in [HIGHWAY_HASH256, HIGHWAY_HASH256_S] {
            let mut hash = algorithm.new();
            std::io::Write::write_all(&mut hash, b"shard bytes").unwrap();
            std::io::Write::flush(&mut hash).unwrap();
            let sum = hash.sum(&[]);
            assert_eq!((sum.len(), hash.size(), hash.block_size()), (32, 32, 32));
            let mut again = algorithm.new();
            again.write_from(b"shard bytes").unwrap();
            assert_eq!(again.sum(&[]), sum, "the same bytes give the same sum");
        }
    }

    #[test]
    fn the_bitrot_algorithms_have_names() {
        for (algorithm, name) in [(SHA256, "sha256"), (BLAKE2B512, "blake2b"), (HIGHWAY_HASH256, "highwayhash256"), (HIGHWAY_HASH256_S, "highwayhash256S")] {
            assert!(algorithm.available());
            assert_eq!(algorithm.string(), name);
            assert_eq!(format!("{algorithm}"), name);
            assert_eq!(bitrot_algorithm_from_string(name), algorithm);
        }
        assert_eq!(bitrot_algorithm_from_string("md5"), BitrotAlgorithm::default());
        assert!(!BitrotAlgorithm(99).available());
        assert_eq!(DEFAULT_BITROT_ALGORITHM, HIGHWAY_HASH256_S);
        assert_eq!(new_bitrot_verifier(SHA256, vec![1, 2]).sum, vec![1, 2]);
    }

    #[test]
    fn only_the_streaming_algorithm_stores_a_hash_per_shard() {
        assert_eq!(bitrot_shard_file_size(100, 10, SHA256), 100);
        assert_eq!(bitrot_shard_file_size(100, 10, HIGHWAY_HASH256_S), 100 + 10 * 32);
        assert_eq!(bitrot_shard_file_size(101, 10, HIGHWAY_HASH256_S), 101 + 11 * 32);
        assert_eq!(bitrot_shard_file_size(0, 10, HIGHWAY_HASH256_S), 0);
    }

    #[test]
    fn a_failed_part_check_is_told_to_the_caller_as_a_number() {
        assert_eq!(conv_part_err_to_int(None), CHECK_PART_SUCCESS);
        assert_eq!(conv_part_err_to_int(Some(&StorageError::FileNotFound.into())), CHECK_PART_FILE_NOT_FOUND);
        assert_eq!(conv_part_err_to_int(Some(&StorageError::FileVersionNotFound.into())), CHECK_PART_FILE_NOT_FOUND);
        assert_eq!(conv_part_err_to_int(Some(&StorageError::FileCorrupt.into())), CHECK_PART_FILE_CORRUPT);
        assert_eq!(conv_part_err_to_int(Some(&StorageError::VolumeNotFound.into())), CHECK_PART_VOLUME_NOT_FOUND);
        assert_eq!(conv_part_err_to_int(Some(&StorageError::DiskNotFound.into())), CHECK_PART_DISK_NOT_FOUND);
        assert_eq!(conv_part_err_to_int(Some(&anyhow::anyhow!("other"))), CHECK_PART_UNKNOWN);
        assert_eq!(conv_part_err_to_int(Some(&anyhow::Error::new(StorageError::FileCorrupt).context("wrapped"))), CHECK_PART_FILE_CORRUPT);
    }
}
