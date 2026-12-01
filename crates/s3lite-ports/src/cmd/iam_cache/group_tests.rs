use super::{IamCache, IamGroupGrants, IamRecordBoundary, IamReplicationAt, new_iam_cache};
use s3lite_auth::{auth, jwt};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::domain::types::typed_errors::{IamError, RequestError};
use s3lite_types::reloc::iam::{
    GroupInfo, IamRevision, IamRevisionIndex, REG_USER, STATUS_ENABLED, UserIdentity, get_group_info_path,
    get_user_identity_path,
};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

fn at(sec: i64) -> Timestamp {
    Timestamp::from_unix(1_720_000_000 + sec, 0).unwrap()
}

pub(super) fn user(name: &str) -> UserIdentity {
    UserIdentity {
        credentials: auth::Credentials {
            access_key: name.into(),
            secret_key: "fixture-user-secret".into(),
            status: auth::ACCOUNT_ON.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

pub(super) fn group(members: &[&str]) -> GroupInfo {
    GroupInfo {
        members: members.iter().map(|name| (*name).into()).collect(),
        status: STATUS_ENABLED.into(),
        ..Default::default()
    }
}

fn membership_cache() -> IamCache {
    let mut cache = new_iam_cache();
    for name in ["kelsey", "marin", "river"] {
        cache.iam_users_map.insert(name.into(), user(name));
    }
    cache
}

#[test]
fn a_group_edit_keeps_existing_grants_and_orders_the_added_members() {
    let cache = membership_cache();
    let ctx = Ctx::background();
    let members = ["marin".into(), "kelsey".into()];
    let (group, result) = cache.add_group_members(&ctx, group(&[]), &members);
    result.unwrap();
    assert_eq!(group.members, ["kelsey", "marin"]);
    let original = group.member_grants["kelsey"];
    let (group, result) = cache.add_group_members(&ctx, group, &["kelsey".into(), "river".into()]);
    result.unwrap();
    assert_eq!(group.members, ["kelsey", "marin", "river"]);
    assert_eq!(group.member_grants["kelsey"], original);
    assert_eq!(cache.effective_group_members(&group), group.members);
}

#[test]
fn an_explicit_local_regrant_advances_past_a_peers_newer_revocation_timestamp() {
    let mut cache = membership_cache();
    let remote_time = Timestamp::now() + Duration::from_secs(60);
    cache.iam_users_map.get_mut("kelsey").unwrap().revoked_before = remote_time;
    let mut record = group(&["kelsey"]);
    record.member_grants.insert("kelsey".into(), remote_time);
    assert!(cache.effective_group_members(&record).is_empty());
    let ctx = Ctx::background().with_value(IamRecordBoundary(remote_time));
    let (record, result) = cache.add_group_members(&ctx, record, &["kelsey".into()]);
    result.unwrap();
    assert_eq!(record.revoked_before, remote_time);
    assert!(record.member_grants["kelsey"].is_after(&remote_time));
    assert_eq!(record.updated_at, record.member_grants["kelsey"]);
    assert_eq!(cache.effective_group_members(&record), ["kelsey"]);
    let stale_boundary = Ctx::background().with_value(IamRecordBoundary(at(5)));
    let (record, result) = cache.add_group_members(&stale_boundary, record, &["kelsey".into()]);
    result.unwrap();
    assert_eq!(record.revoked_before, remote_time);
}

fn replicated(at: Timestamp, grants: &[(&str, Timestamp)]) -> Ctx {
    let grants = grants.iter().map(|(name, grant)| ((*name).into(), *grant)).collect::<HashMap<_, _>>();
    Ctx::background().with_value(IamReplicationAt(at)).with_value(IamGroupGrants(grants))
}

#[test]
fn replication_retains_newer_grants_and_refuses_memberships_older_than_a_revocation() {
    let mut cache = membership_cache();
    cache.iam_users_map.get_mut("marin").unwrap().revoked_before = at(30);
    let mut record = group(&["kelsey"]);
    record.member_grants.insert("kelsey".into(), at(40));
    let ctx = replicated(at(50), &[("kelsey", at(20)), ("marin", at(20)), ("river", at(45))]);
    let (record, result) = cache.add_group_members(&ctx, record, &["kelsey".into(), "marin".into(), "river".into()]);
    result.unwrap();
    assert_eq!(record.updated_at, at(50));
    assert_eq!(record.members, ["kelsey", "river"]);
    assert_eq!(record.member_grants["kelsey"], at(40));
    assert_eq!(record.member_grants["river"], at(45));
}

#[test]
fn a_grant_cannot_postdate_the_replicated_record_that_carries_it() {
    let cache = membership_cache();
    let ctx = replicated(at(40), &[("kelsey", at(50))]);
    let (record, result) = cache.add_group_members(&ctx, group(&[]), &["kelsey".into()]);
    assert!(s3lite_errkit::has(&result.unwrap_err(), &RequestError::InvalidArgument));
    assert!(record.members.is_empty());
}

#[test]
fn a_legacy_replication_record_only_adds_unrevoked_members() {
    let mut cache = membership_cache();
    cache.iam_users_map.get_mut("marin").unwrap().revoked_before = at(10);
    let ctx = Ctx::background().with_value(IamReplicationAt(at(30)));
    let mut record = group(&["kelsey"]);
    record.member_grants.insert("kelsey".into(), at(20));
    let members = ["kelsey".into(), "marin".into(), "river".into()];
    let (record, result) = cache.add_group_members(&ctx, record, &members);
    result.unwrap();
    assert_eq!(record.members, ["kelsey", "river"]);
    assert_eq!(record.member_grants["kelsey"], at(20));
    assert_eq!(record.member_grants["river"], at(30));
}

fn observe(index: &IamRevisionIndex, path: &str, revision: IamRevision) {
    let json = serde_json::to_vec(&revision).unwrap();
    index.observe(path, &json);
}

#[test]
fn persisted_revisions_invalidate_cached_memberships_and_removal_keeps_other_groups() {
    let index = Arc::new(IamRevisionIndex::default());
    let mut cache = membership_cache();
    cache.revisions = Some(index.clone());
    for (name, members) in [("builders", &["kelsey", "marin"]), ("auditors", &["kelsey", "river"])] {
        let mut record = group(members);
        record.member_grants.insert("kelsey".into(), at(20));
        cache.iam_groups_map.insert(name.into(), record);
    }
    cache.update_group_memberships_map("missing", None);
    cache.build_user_group_memberships();
    assert_eq!(cache.effective_user_groups("kelsey").len(), 2);
    let revoked = IamRevision { updated_at: at(35), revoked_before: at(30), ..Default::default() };
    observe(&index, &get_group_info_path("auditors"), revoked);
    assert_eq!(cache.effective_user_groups("kelsey"), ["builders"]);
    let deleted = IamRevision { updated_at: at(35), deleted: true, ..Default::default() };
    observe(&index, &get_group_info_path("builders"), deleted);
    assert!(cache.effective_user_groups("kelsey").is_empty());
    cache.remove_group_from_memberships_map("builders");
    assert!(cache.iam_user_group_memberships["river"].includes("auditors"));
    assert!(!cache.iam_user_group_memberships["marin"].includes("builders"));
    cache.iam_groups_map.remove("auditors");
    assert!(cache.effective_user_groups("river").is_empty());
}

#[test]
fn a_persisted_user_deletion_stops_an_old_group_checkpoint_from_granting_membership() {
    let index = Arc::new(IamRevisionIndex::default());
    let mut cache = membership_cache();
    let revision = IamRevision { updated_at: at(60), revoked_before: at(60), deleted: true, ..Default::default() };
    observe(&index, &get_user_identity_path("marin", REG_USER), revision);
    cache.revisions = Some(index);
    let record = group(&["marin", "kelsey"]);
    cache.update_group_memberships_map("builders", Some(&record));
    assert_eq!(cache.effective_group_members(&record), ["kelsey"]);
    assert!(!cache.iam_user_group_memberships.contains_key("marin"));
}

#[test]
fn a_legacy_replication_record_cannot_restore_a_deleted_user_or_a_revoked_group_membership() {
    let index = Arc::new(IamRevisionIndex::default());
    let mut cache = membership_cache();
    let deleted = IamRevision { deleted: true, updated_at: at(20), ..Default::default() };
    observe(&index, &get_user_identity_path("marin", REG_USER), deleted);
    cache.revisions = Some(index);
    let ctx = Ctx::background().with_value(IamReplicationAt(at(60)));
    let (record, result) = cache.add_group_members(&ctx, group(&[]), &["marin".into()]);
    result.unwrap();
    assert!(record.members.is_empty());
    let revoked = GroupInfo { revoked_before: at(40), ..group(&[]) };
    let (record, result) = cache.add_group_members(&ctx, revoked, &["river".into()]);
    result.unwrap();
    assert!(record.members.is_empty());
}

fn session(name: &str) -> UserIdentity {
    let mut identity = user(name);
    identity.credentials.parent_user = "kelsey".into();
    identity.credentials.session_token = "fixture-session".into();
    identity.credentials.expiration = Timestamp::now() + Duration::from_secs(60);
    identity
}

#[test]
fn group_edits_reject_unknown_users_and_temporary_credentials() {
    let mut cache = membership_cache();
    cache.iam_users_map.insert("session-key".into(), session("session-key"));
    let ctx = Ctx::background();
    let (_, missing) = cache.add_group_members(&ctx, group(&[]), &["unknown".into()]);
    assert!(s3lite_errkit::has(&missing.unwrap_err(), &IamError::NoSuchUser));
    let (_, temporary) = cache.add_group_members(&ctx, group(&[]), &["session-key".into()]);
    assert!(s3lite_errkit::has(&temporary.unwrap_err(), &IamError::IAMActionNotAllowed));
    let mut service = user("service-key");
    service.credentials.parent_user = "river".into();
    service.credentials.session_token = "fixture-session".into();
    service.credentials.claims.insert(auth::IAM_POLICY_CLAIM_NAME_SA.into(), serde_json::json!("inherited-policy"));
    cache.iam_users_map.insert("service-key".into(), service);
    let (_, service) = cache.add_group_members(&ctx, group(&[]), &["service-key".into()]);
    assert!(s3lite_errkit::has(&service.unwrap_err(), &IamError::IAMActionNotAllowed));
}

#[test]
fn validated_claims_distinguish_temporary_users_from_service_accounts() {
    let mut cache = membership_cache();
    cache
        .update_user_with_claims("river", user("river"), &|_| panic!("a long-lived user has no claims to read"))
        .unwrap();
    let temp = session("temp-key");
    cache.update_user_with_claims("temp-key", temp, &|_| Ok(jwt::MapClaims::default())).unwrap();
    assert!(cache.iam_sts_accounts_map.contains_key("temp-key"));
    let mut service_claims = jwt::MapClaims::default();
    service_claims.set(auth::IAM_POLICY_CLAIM_NAME_SA, serde_json::json!("inherited-policy"));
    cache.update_user_with_claims("service-key", session("service-key"), &|_| Ok(service_claims.clone())).unwrap();
    let service = &cache.iam_users_map["service-key"].credentials;
    assert!(service.is_service_account());
    let error = cache.update_user_with_claims("invalid", session("invalid"), &|_| anyhow::bail!("claims unreadable"));
    assert_eq!(error.unwrap_err().to_string(), "claims unreadable");
    assert!(!cache.iam_sts_accounts_map.contains_key("invalid"));
}

#[test]
fn a_disabled_internal_parent_disables_its_temporary_session() {
    let mut cache = membership_cache();
    let credentials = session("temp-key").credentials;
    cache.iam_users_map.remove("kelsey");
    assert!(!cache.parent_disabled(&credentials));
    let mut disabled = user("kelsey");
    disabled.credentials.status = auth::ACCOUNT_OFF.into();
    cache.iam_users_map.insert("kelsey".into(), disabled);
    assert!(cache.parent_disabled(&credentials));
    let mut service = credentials;
    service.claims.insert(auth::IAM_POLICY_CLAIM_NAME_SA.into(), serde_json::json!("inherited-policy"));
    assert!(!cache.parent_disabled(&service));
    assert!(!cache.parent_disabled(&user("river").credentials));
}
