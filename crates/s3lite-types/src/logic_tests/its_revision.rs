use crate::reloc::iam::{
    GroupInfo, IamRevision, IamRevisionIndex, MappedPolicyMap, PolicyDoc, REG_USER,
    STATUS_ENABLED, STS_USER, SVC_USER, UNKNOWN_IAM_USER_TYPE, default_policy_doc,
    get_group_info_path, get_mapped_policy_path, get_policy_doc_path, get_user_identity_path,
    iam_mapping_parent_path, mapped_policies_to_map, new_group_info, new_mapped_policy,
    new_policy_doc, new_user_identity,
};
use s3lite_time::Timestamp;
use crate::reloc::ilm::{
    LcEventSrc, completed_restore_obj, is_restored_object_on_disk, ongoing_restore_obj,
    parse_restore_obj_status, parse_restore_request,
};
use crate::logic_tests::constants::USER_PATH;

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
