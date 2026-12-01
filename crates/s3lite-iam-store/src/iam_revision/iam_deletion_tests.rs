use super::*;
use std::time::Duration;

fn after(base: &Timestamp, seconds: u64) -> Timestamp {
    base.clone() + Duration::from_secs(seconds)
}

fn issued(claim: Option<&Timestamp>) -> auth::Credentials {
    let mut credentials = auth::Credentials::default();
    if let Some(issued_at) = claim {
        credentials.claims.insert(IAM_PARENT_REVOCATION_CLAIM.to_string(), serde_json::Value::String(issued_at.to_rfc3339_nano()));
    }
    credentials
}

#[test]
fn a_credential_survives_a_revocation_only_when_it_proves_that_it_was_issued_after_it() {
    let boundary = Timestamp::now();
    assert!(iam_credential_survives_revocation(&issued(None), Timestamp::default()), "nothing was revoked");
    assert!(!iam_credential_survives_revocation(&issued(None), boundary.clone()), "a credential that proves nothing does not survive");
    let mut garbled = auth::Credentials::default();
    garbled.claims.insert(IAM_PARENT_REVOCATION_CLAIM.to_string(), serde_json::json!("yesterday"));
    assert!(!iam_credential_survives_revocation(&garbled, boundary.clone()));
    assert!(!iam_credential_survives_revocation(&issued(Some(&Timestamp::from_unix(boundary.timestamp() - 5, 0).unwrap())), boundary.clone()), "issued before the revocation");
    assert!(iam_credential_survives_revocation(&issued(Some(&after(&boundary, 5))), boundary.clone()));
}

#[test]
fn the_children_of_a_parent_that_was_revoked_by_a_peer_are_deleted_unless_they_were_issued_after_it() {
    let at = Timestamp::now();
    let ctx = Ctx::background();
    let survivor = UserIdentity { credentials: issued(Some(&after(&at, 5))), ..Default::default() };
    let old = UserIdentity { credentials: issued(None), updated_at: after(&at, 9), ..Default::default() };

    // a deletion that is no replication deletes every child, with the context it has
    assert!(iam_child_deletion_context(ctx.clone(), &old).1);
    let replicated = with_iam_replication_time(&ctx, at.clone());
    assert!(!iam_child_deletion_context(replicated.clone(), &survivor).1, "a child issued after the revocation is kept");
    let (moved, deleted) = iam_child_deletion_context(replicated.clone(), &old);
    assert!(deleted);
    assert_eq!(iam_replication_time(&moved).0, old.updated_at, "a child that a peer edited later is deleted at the time of its edit");
    let unedited = UserIdentity { credentials: issued(None), updated_at: after(&at, 0), ..Default::default() };
    let (same, deleted) = iam_child_deletion_context(replicated, &unedited);
    assert!(deleted && iam_replication_time(&same).0 == at);
    // a replicated deletion at no time deletes the child, whoever issued it
    let (_, deleted) = iam_child_deletion_context(with_iam_replication_time(&ctx, Timestamp::default()), &survivor);
    assert!(deleted);
}

#[test]
fn the_time_of_a_record_is_written_into_the_kind_of_record_it_is() {
    let stamp = Timestamp::now();
    let mut identity = UserIdentity::default();
    set_iam_record_updated_at(&mut identity, &stamp);
    assert_eq!(identity.updated_at, stamp);
    let mut group = GroupInfo::default();
    set_iam_record_updated_at(&mut group, &stamp);
    assert_eq!(group.updated_at, stamp);
    let mut mapping = MappedPolicy::default();
    set_iam_record_updated_at(&mut mapping, &stamp);
    assert_eq!(mapping.updated_at, stamp);
    let mut document = PolicyDoc::default();
    set_iam_record_updated_at(&mut document, &stamp);
    assert_eq!(document.update_date, stamp);
    let mut other = 7u32;
    set_iam_record_updated_at(&mut other, &stamp);
    assert_eq!(other, 7, "a record of another kind has no time");
}

#[test]
fn tombstone_items_name_the_record_that_the_peer_must_delete() {
    let app = AppState::new();
    let stamp = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let revision = IamRevision {
        deleted: true,
        updated_at: stamp.clone(),
        credentials: auth::Credentials { parent_user: "reader".into(), ..Default::default() },
        ..Default::default()
    };
    for (path, item_type) in [
        ("config/iam/users/reader/identity.json", admin_types::SRIAM_ITEM_IAM_USER),
        ("config/iam/groups/auditors/members.json", admin_types::SRIAM_ITEM_GROUP_INFO),
        ("config/iam/service-accounts/audit-key/identity.json", admin_types::SRIAM_ITEM_SVC_ACC),
        ("config/iam/sts/audit-token/identity.json", IAM_STS_DELETE_TYPE),
        ("config/iam/policies/audit/policy.json", admin_types::SRIAM_ITEM_POLICY),
        ("config/iam/policydb/groups/auditors.json", admin_types::SRIAM_ITEM_POLICY_MAPPING),
        ("config/iam/policydb/sts-users/reader.json", admin_types::SRIAM_ITEM_POLICY_MAPPING),
        ("config/iam/policydb/service-accounts/audit-key.json", admin_types::SRIAM_ITEM_POLICY_MAPPING),
        ("config/iam/policydb/users/reader.json", admin_types::SRIAM_ITEM_POLICY_MAPPING),
    ] {
        let (item, replicate) = iam_deletion_item(&app.iam, path, revision.clone());
        assert!(replicate, "{path}");
        assert_eq!(item.type_, item_type);
        assert_eq!(item.updated_at, stamp);
        assert_eq!(iam_deletion_path(&item), path);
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
    let root_deletion = IamRevision {
        credentials: auth::Credentials { parent_user: "local-root".into(), ..Default::default() },
        ..tombstone.clone()
    };
    assert!(!iam_deletion_item(&app.iam, &root_account, root_deletion).1);

    let expired = IamRevision { expires_at: Timestamp::from_secs_nanos(1_700_000_000, 0), ..tombstone };
    let token = get_user_identity_path("expired-token", STS_USER);
    assert!(!iam_deletion_item(&app.iam, &token, expired).1);
}

#[test]
fn deletion_replay_carries_revocation_boundaries_before_the_policy_tombstone() {
    let app = AppState::new();
    let before = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let active = IamRevision { updated_at: after(&before, 10), revoked_before: before.clone(), ..Default::default() };
    let expiry = after(&Timestamp::now(), 900);
    let sts = IamRevision { updated_at: before.clone(), expires_at: expiry.clone(), deleted: true, ..Default::default() };
    let policy = IamRevision { updated_at: before.clone(), deleted: true, ..Default::default() };
    let group_path = get_group_info_path("auditors");
    let user_path = get_user_identity_path("reader", REG_USER);
    let snapshot = HashMap::from([
        (get_policy_doc_path("audit"), policy),
        (group_path.clone(), active.clone()),
        (user_path.clone(), active),
        (get_user_identity_path("audit-token", STS_USER), sts),
    ]);

    let replay = deletion_replication_items(&app.iam, &snapshot);
    let types: Vec<_> = replay.iter().map(|item| item.type_.as_str()).collect();
    assert_eq!(types, [
        IAM_USER_BOUNDARY_TYPE, IAM_STS_DELETE_TYPE, IAM_GROUP_BOUNDARY_TYPE, admin_types::SRIAM_ITEM_POLICY,
    ]);
    assert_eq!(replay[0].user_revocation.as_ref().unwrap().before, before);
    assert_eq!(replay[1].sts_expires_at, expiry);
    assert_eq!(replay[2].group_revocation.as_ref().unwrap().before, before);
    assert_eq!(iam_replication_marker(&replay[0]).0, user_path);
    assert_eq!(iam_replication_marker(&replay[2]).0, group_path);
}

#[test]
fn a_live_record_and_an_unrelated_config_path_are_not_replayed_as_deletions() {
    let app = AppState::new();
    let (item, replicate) = iam_deletion_item(&app.iam, &get_user_identity_path("reader", REG_USER), IamRevision { updated_at: Timestamp::now(), ..Default::default() });
    assert!(!replicate, "a record that is not a tombstone describes no deletion");
    assert!(item.type_.is_empty(), "and it leaves nothing behind");

    let tombstone = IamRevision { deleted: true, ..Default::default() };
    let (item, replicate) = iam_deletion_item(&app.iam, "config/iam/notifications/audit.json", tombstone.clone());
    assert!(!replicate, "a config path outside the IAM records is not a replicated deletion");
    assert!(item.type_.is_empty());

    let (item, replicate) = iam_deletion_item(&app.iam, "config/iam/policydb/groups", tombstone);
    assert!(!replicate, "a policydb path naming no user or group file maps to nothing");
    assert!(item.type_.is_empty());
}

#[test]
fn a_tombstone_goes_out_as_the_deletion_it_is_and_undescribable_records_are_left_out() {
    let app = AppState::new();
    let tombstone = IamRevision { deleted: true, ..Default::default() };
    let snapshot = HashMap::from([
        (get_user_identity_path("reader", REG_USER), tombstone.clone()),
        (get_group_info_path("auditors"), tombstone.clone()),
        ("config/iam/notifications/audit.json".to_string(), tombstone),
    ]);

    let replay = deletion_replication_items(&app.iam, &snapshot);
    let types: Vec<_> = replay.iter().map(|item| item.type_.as_str()).collect();
    assert_eq!(types, [admin_types::SRIAM_ITEM_IAM_USER, admin_types::SRIAM_ITEM_GROUP_INFO], "in replay order, without the unrelated path");
    assert!(replay.iter().all(|item| item.user_revocation.is_none() && item.group_revocation.is_none()), "a deleted record is replayed as its deletion, not as a revocation boundary");
    assert_eq!(iam_deletion_path(&replay[0].sriam_item), get_user_identity_path("reader", REG_USER));
    assert_eq!(iam_deletion_path(&replay[1].sriam_item), get_group_info_path("auditors"));
}

#[test]
fn only_a_whole_removal_maps_a_replication_item_back_to_its_path() {
    let group = |is_remove: bool, members: Vec<String>| admin_types::SRIAMItem {
        type_: admin_types::SRIAM_ITEM_GROUP_INFO.to_string(),
        group_info: Some(admin_types::SRGroupInfo { update_req: admin_types::GroupAddRemove { group: "auditors".into(), is_remove, members, ..Default::default() }, ..Default::default() }),
        ..Default::default()
    };
    assert_eq!(iam_deletion_path(&group(true, Vec::new())), get_group_info_path("auditors"));
    assert!(iam_deletion_path(&group(false, vec!["reader".into()])).is_empty(), "adding a member is not a deletion");
    assert!(iam_deletion_path(&group(true, vec!["reader".into()])).is_empty(), "removing one member does not delete the group");

    let mapping = |policy: &str| admin_types::SRIAMItem {
        type_: admin_types::SRIAM_ITEM_POLICY_MAPPING.to_string(),
        policy_mapping: Some(admin_types::SRPolicyMapping { user_or_group: "reader".into(), user_type: REG_USER as i32, policy: policy.into(), ..Default::default() }),
        ..Default::default()
    };
    assert_eq!(iam_deletion_path(&mapping("")), get_mapped_policy_path("reader", REG_USER, false));
    assert!(iam_deletion_path(&mapping("{\"Version\":\"2012-10-17\"}")).is_empty(), "a mapping that carries its policies is an update, not a deletion");

    let document = admin_types::SRIAMItem { type_: admin_types::SRIAM_ITEM_POLICY.to_string(), name: "audit".into(), policy: b"{}".to_vec(), ..Default::default() };
    assert!(iam_deletion_path(&document).is_empty(), "a policy document sent in full is not a deletion");
    let other = admin_types::SRIAMItem { type_: "iamBucketQuota".into(), name: "reader".into(), ..Default::default() };
    assert!(iam_deletion_path(&other).is_empty(), "an item of another kind names no path");
}
