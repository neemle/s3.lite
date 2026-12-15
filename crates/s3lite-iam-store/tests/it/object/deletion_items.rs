use s3lite_iam_store::internal::auth;
use s3lite_iam_store::{
    AppState, IAM_GROUP_BOUNDARY_TYPE, IAM_PARENT_REVOCATION_CLAIM, IAM_STS_DELETE_TYPE, IAM_USER_BOUNDARY_TYPE,
    IamRevision, SITE_REPLICATOR_SVC_ACC, admin_types, deletion_replication_items, iam_child_deletion_context,
    iam_credential_survives_revocation, iam_deletion_item, iam_deletion_path, iam_replication_marker,
    iam_replication_time, with_iam_replication_time,
};
use s3lite_types::reloc::iam::{
    REG_USER, STS_USER, SVC_USER, UserIdentity, get_group_info_path, get_mapped_policy_path, get_policy_doc_path,
    get_user_identity_path,
};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::time::Duration;

fn after(base: &Timestamp, seconds: u64) -> Timestamp {
    base.clone() + Duration::from_secs(seconds)
}

fn issued(claim: Option<&Timestamp>) -> auth::Credentials {
    let mut credentials = auth::Credentials::default();
    if let Some(issued_at) = claim {
        let value = serde_json::Value::String(issued_at.to_rfc3339_nano());
        credentials.claims.insert(IAM_PARENT_REVOCATION_CLAIM.to_string(), value);
    }
    credentials
}

#[test]
fn a_credential_survives_a_revocation_only_when_it_proves_that_it_was_issued_after_it() {
    let boundary = Timestamp::now();
    let earlier = Timestamp::from_unix(boundary.timestamp() - 5, 0).unwrap();
    assert!(iam_credential_survives_revocation(&issued(None), Timestamp::default()), "nothing was revoked");
    assert!(!iam_credential_survives_revocation(&issued(None), boundary.clone()), "it proves nothing");
    let mut garbled = auth::Credentials::default();
    garbled.claims.insert(IAM_PARENT_REVOCATION_CLAIM.to_string(), serde_json::json!("yesterday"));
    assert!(!iam_credential_survives_revocation(&garbled, boundary.clone()));
    assert!(!iam_credential_survives_revocation(&issued(Some(&earlier)), boundary.clone()), "issued before");
    assert!(iam_credential_survives_revocation(&issued(Some(&after(&boundary, 5))), boundary.clone()));
}

#[test]
fn the_children_of_a_revoked_parent_are_deleted_unless_they_were_issued_after_it() {
    let at = Timestamp::now();
    let ctx = Ctx::background();
    let survivor = UserIdentity { credentials: issued(Some(&after(&at, 5))), ..Default::default() };
    let old = UserIdentity { credentials: issued(None), updated_at: after(&at, 9), ..Default::default() };

    assert!(iam_child_deletion_context(ctx.clone(), &old).1, "a local deletion deletes every child");
    let replicated = with_iam_replication_time(&ctx, at.clone());
    assert!(!iam_child_deletion_context(replicated.clone(), &survivor).1, "issued after the revocation: kept");
    let (moved, deleted) = iam_child_deletion_context(replicated.clone(), &old);
    assert!(deleted);
    assert_eq!(iam_replication_time(&moved).0, old.updated_at, "deleted at the time of the peer's later edit");
    let unedited = UserIdentity { credentials: issued(None), updated_at: after(&at, 0), ..Default::default() };
    let (same, deleted) = iam_child_deletion_context(replicated, &unedited);
    assert!(deleted && iam_replication_time(&same).0 == at);
    assert!(iam_child_deletion_context(with_iam_replication_time(&ctx, Timestamp::default()), &survivor).1);
}

#[test]
fn tombstone_items_name_the_record_that_the_peer_must_delete() {
    let app = AppState::new();
    let stamp = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let parent = auth::Credentials { parent_user: "reader".into(), ..Default::default() };
    let revision = IamRevision { deleted: true, updated_at: stamp.clone(), credentials: parent, ..Default::default() };
    let mapping = admin_types::SRIAM_ITEM_POLICY_MAPPING;
    for (path, item_type) in [
        ("config/iam/users/reader/identity.json", admin_types::SRIAM_ITEM_IAM_USER),
        ("config/iam/groups/auditors/members.json", admin_types::SRIAM_ITEM_GROUP_INFO),
        ("config/iam/service-accounts/audit-key/identity.json", admin_types::SRIAM_ITEM_SVC_ACC),
        ("config/iam/sts/audit-token/identity.json", IAM_STS_DELETE_TYPE),
        ("config/iam/policies/audit/policy.json", admin_types::SRIAM_ITEM_POLICY),
        ("config/iam/policydb/groups/auditors.json", mapping),
        ("config/iam/policydb/sts-users/reader.json", mapping),
        ("config/iam/policydb/service-accounts/audit-key.json", mapping),
        ("config/iam/policydb/users/reader.json", mapping),
    ] {
        let (item, replicate) = iam_deletion_item(&app.iam, path, revision.clone());
        assert!(replicate, "{path}");
        assert_eq!((item.type_.as_str(), item.updated_at.clone()), (item_type, stamp.clone()));
        assert_eq!(iam_deletion_path(&item), path);
    }
    for unrelated in ["config/iam/notifications/audit.json", "config/iam/policydb/stray.json"] {
        assert!(!iam_deletion_item(&app.iam, unrelated, revision.clone()).1, "{unrelated}");
    }
}

#[test]
fn expired_sts_and_local_service_account_deletions_are_excluded_from_replay() {
    let app = AppState::new();
    *app.iam.active_cred.write() = auth::create_credentials("local-root", "unit-test-root-secret").unwrap();
    let tombstone = IamRevision { deleted: true, ..Default::default() };
    let replicator = get_user_identity_path(SITE_REPLICATOR_SVC_ACC, SVC_USER);
    assert!(!iam_deletion_item(&app.iam, &replicator, tombstone.clone()).1);

    let root_account = get_user_identity_path("root-tool", SVC_USER);
    let parent = auth::Credentials { parent_user: "local-root".into(), ..Default::default() };
    let root_deletion = IamRevision { credentials: parent, ..tombstone.clone() };
    assert!(!iam_deletion_item(&app.iam, &root_account, root_deletion).1);

    let expired = IamRevision { expires_at: Timestamp::from_secs_nanos(1_700_000_000, 0), ..tombstone.clone() };
    let token = get_user_identity_path("expired-token", STS_USER);
    assert!(!iam_deletion_item(&app.iam, &token, expired).1);
    let live = IamRevision { deleted: false, ..tombstone };
    assert!(!iam_deletion_item(&app.iam, &token, live).1, "a live record is not a deletion");
}

/// Revocation boundaries of a live user and group, a policy tombstone and a live STS tombstone.
fn boundary_snapshot(before: &Timestamp, expiry: &Timestamp) -> HashMap<String, IamRevision> {
    let active = IamRevision { updated_at: after(before, 10), revoked_before: before.clone(), ..Default::default() };
    let tombstone = IamRevision { updated_at: before.clone(), deleted: true, ..Default::default() };
    let sts = IamRevision { expires_at: expiry.clone(), ..tombstone.clone() };
    HashMap::from([
        (get_policy_doc_path("audit"), tombstone),
        (get_group_info_path("auditors"), active.clone()),
        (get_user_identity_path("reader", REG_USER), active),
        (get_user_identity_path("audit-token", STS_USER), sts),
    ])
}

#[test]
fn deletion_replay_carries_revocation_boundaries_before_the_policy_tombstone() {
    let app = AppState::new();
    let before = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let expiry = after(&Timestamp::now(), 900);
    let replay = deletion_replication_items(&app.iam, &boundary_snapshot(&before, &expiry));
    let types: Vec<_> = replay.iter().map(|item| item.type_.as_str()).collect();
    let policy = admin_types::SRIAM_ITEM_POLICY;
    assert_eq!(types, [IAM_USER_BOUNDARY_TYPE, IAM_STS_DELETE_TYPE, IAM_GROUP_BOUNDARY_TYPE, policy]);
    assert_eq!(replay[0].user_revocation.as_ref().unwrap().before, before);
    assert_eq!(replay[1].sts_expires_at, expiry);
    assert_eq!(replay[2].group_revocation.as_ref().unwrap().before, before);
    assert_eq!(iam_replication_marker(&replay[0]).0, get_user_identity_path("reader", REG_USER));
    assert_eq!(iam_replication_marker(&replay[2]).0, get_group_info_path("auditors"));
    assert!(iam_replication_marker(&replay[3]).1.starts_with(&format!("{policy}:")));
}

#[test]
fn deleted_users_and_groups_are_replayed_as_deletions_without_unrelated_paths() {
    let app = AppState::new();
    let tombstone = IamRevision { deleted: true, ..Default::default() };
    let snapshot = HashMap::from([
        (get_user_identity_path("reader", REG_USER), tombstone.clone()),
        (get_group_info_path("auditors"), tombstone.clone()),
        ("config/iam/notifications/audit.json".to_string(), tombstone),
    ]);
    let replay = deletion_replication_items(&app.iam, &snapshot);
    let types: Vec<_> = replay.iter().map(|item| item.type_.as_str()).collect();
    assert_eq!(types, [admin_types::SRIAM_ITEM_IAM_USER, admin_types::SRIAM_ITEM_GROUP_INFO]);
    assert!(replay.iter().all(|item| item.user_revocation.is_none() && item.group_revocation.is_none()));
    assert_eq!(iam_deletion_path(&replay[0].sriam_item), get_user_identity_path("reader", REG_USER));
    assert_eq!(iam_deletion_path(&replay[1].sriam_item), get_group_info_path("auditors"));
}

fn group_item(is_remove: bool, members: Vec<String>) -> admin_types::SRIAMItem {
    let update_req = admin_types::GroupAddRemove { group: "auditors".into(), is_remove, members, ..Default::default() };
    admin_types::SRIAMItem {
        type_: admin_types::SRIAM_ITEM_GROUP_INFO.to_string(),
        group_info: Some(admin_types::SRGroupInfo { update_req, ..Default::default() }),
        ..Default::default()
    }
}

fn mapping_item(policy: &str) -> admin_types::SRIAMItem {
    let mapping = admin_types::SRPolicyMapping {
        user_or_group: "reader".into(),
        user_type: REG_USER as i32,
        policy: policy.into(),
        ..Default::default()
    };
    admin_types::SRIAMItem {
        type_: admin_types::SRIAM_ITEM_POLICY_MAPPING.to_string(),
        policy_mapping: Some(mapping),
        ..Default::default()
    }
}

#[test]
fn only_a_whole_removal_maps_a_replication_item_back_to_its_path() {
    assert_eq!(iam_deletion_path(&group_item(true, Vec::new())), get_group_info_path("auditors"));
    assert!(iam_deletion_path(&group_item(false, vec!["reader".into()])).is_empty(), "adding a member");
    assert!(iam_deletion_path(&group_item(true, vec!["reader".into()])).is_empty(), "removing one member");
    assert_eq!(iam_deletion_path(&mapping_item("")), get_mapped_policy_path("reader", REG_USER, false));
    assert!(iam_deletion_path(&mapping_item("audit")).is_empty(), "a mapping with policies is an update");
    let type_ = admin_types::SRIAM_ITEM_POLICY.to_string();
    let document = admin_types::SRIAMItem { type_, name: "audit".into(), policy: b"{}".to_vec(), ..Default::default() };
    assert!(iam_deletion_path(&document).is_empty(), "a document sent in full is not a deletion");
    let other = admin_types::SRIAMItem { type_: "iamBucketQuota".into(), name: "reader".into(), ..Default::default() };
    assert!(iam_deletion_path(&other).is_empty(), "an item of another kind names no path");
}
