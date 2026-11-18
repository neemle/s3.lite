//! `iamCache` group records: who may be added to a group with which grant time, the groups a user is effectively in,
//! and the policies of several groups at once.
use crate::iam_cache::{group, session_of, user, with_index, FakeLoader};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::iam_cache::{iam_replication_time, new_iam_cache, IamCache, IamGroupGrants, IamRecordBoundary, IamReplicationAt};
use s3lite_time::Timestamp;
use s3lite_types::domain::types::{IamError, RequestError};
use s3lite_types::reloc::iam::{
    UserIdentity,
    get_group_info_path, get_mapped_policy_path, get_user_identity_path, new_mapped_policy, IamRevision, LDAP_USERS_SYS_TYPE, REG_USER, SRV_USERS_SYS_TYPE,
    STATUS_DISABLED, STS_USER,
};
use std::collections::HashMap;
use std::sync::Arc;

fn cache_with_users(names: &[&str]) -> IamCache {
    let mut cache = new_iam_cache();
    for name in names {
        cache.iam_users_map.insert((*name).to_string(), user(name));
    }
    cache
}

fn minutes(count: u64) -> std::time::Duration {
    std::time::Duration::from_secs(count * 60)
}

fn names(members: &[&str]) -> Vec<String> {
    members.iter().map(|member| (*member).to_string()).collect()
}

fn tombstone() -> Vec<u8> {
    serde_json::to_vec(&IamRevision { deleted: true, ..Default::default() }).unwrap()
}

#[test]
fn a_regular_user_is_added_with_a_grant_time_and_a_second_add_keeps_the_grant() {
    let cache = cache_with_users(&["alice", "bob"]);
    let (record, result) = cache.add_group_members(&Ctx::background(), group(&[]), &names(&["bob", "alice"]));
    result.unwrap();
    assert_eq!(record.members, vec!["alice", "bob"], "the members are sorted");
    assert!(!record.updated_at.is_zero());
    let granted = record.member_grants["alice"].clone();
    assert!(!granted.is_zero());

    let (record, result) = cache.add_group_members(&Ctx::background(), record, &names(&["alice"]));
    result.unwrap();
    assert_eq!(record.member_grants["alice"], granted, "editing the group is not reissuing every grant");
}

#[test]
fn only_an_existing_regular_user_can_be_a_member() {
    let mut cache = cache_with_users(&["alice"]);
    let (_, result) = cache.add_group_members(&Ctx::background(), group(&[]), &names(&["ghost"]));
    assert!(s3lite_errkit::has(&result.unwrap_err(), &IamError::NoSuchUser));

    let mut session = session_of("alice");
    session.credentials.access_key = "sts-key".to_string();
    cache.iam_users_map.insert("sts-key".to_string(), session);
    let (_, result) = cache.add_group_members(&Ctx::background(), group(&[]), &names(&["sts-key"]));
    assert!(s3lite_errkit::has(&result.unwrap_err(), &IamError::IAMActionNotAllowed), "a temporary credential");

    let mut service = user("svc");
    service.credentials.parent_user = "alice".to_string();
    service.credentials.claims.insert("sa-policy".to_string(), serde_json::json!("inherited"));
    cache.iam_users_map.insert("svc".to_string(), service);
    let (_, result) = cache.add_group_members(&Ctx::background(), group(&[]), &names(&["svc"]));
    assert!(s3lite_errkit::has(&result.unwrap_err(), &IamError::IAMActionNotAllowed), "a service account");
}

#[test]
fn a_record_boundary_of_the_context_only_ever_moves_the_group_boundary_forward() {
    let cache = cache_with_users(&["alice"]);
    let boundary = Timestamp::now() + minutes(10);
    let context = Ctx::background().with_value(IamRecordBoundary(boundary.clone()));
    let (record, result) = cache.add_group_members(&context, group(&[]), &names(&["alice"]));
    result.unwrap();
    assert_eq!(record.revoked_before, boundary);
    assert!(record.member_grants["alice"].is_after(&boundary), "the grant is after the boundary that applies");
    assert!(record.updated_at.is_after(&boundary), "and the record is as young as its youngest grant");

    let older = Ctx::background().with_value(IamRecordBoundary(Timestamp::now()));
    let (kept, result) = cache.add_group_members(&older, record, &names(&["alice"]));
    result.unwrap();
    assert_eq!(kept.revoked_before, boundary, "a boundary that is not later changes nothing");
}

#[test]
fn a_user_revocation_pushes_the_grant_behind_the_revocation() {
    let mut cache = cache_with_users(&["alice"]);
    let revoked = Timestamp::now() + minutes(5);
    cache.iam_users_map.get_mut("alice").unwrap().revoked_before = revoked.clone();
    let (record, result) = cache.add_group_members(&Ctx::background(), group(&[]), &names(&["alice"]));
    result.unwrap();
    assert!(record.member_grants["alice"].is_after(&revoked));
    assert_eq!(cache.effective_group_members(&record), vec!["alice"]);
    assert_eq!(cache.user_revocation("alice").revoked_before, revoked);
}

#[test]
fn a_previous_grant_of_a_removed_member_is_never_moved_back() {
    let cache = cache_with_users(&["alice"]);
    let mut record = group(&[]);
    let far = Timestamp::now() + minutes(30);
    record.member_grants.insert("alice".to_string(), far.clone());
    let (record, result) = cache.add_group_members(&Ctx::background(), record, &names(&["alice"]));
    result.unwrap();
    assert!(record.member_grants["alice"].is_after(&far), "the new grant follows the old one");
}

fn replicated(origin: &Timestamp, grants: Option<HashMap<String, Timestamp>>) -> Ctx {
    let context = Ctx::background().with_value(IamReplicationAt(origin.clone()));
    match grants {
        Some(grants) => context.with_value(IamGroupGrants(grants)),
        None => context,
    }
}

#[test]
fn the_replication_time_of_the_context_is_reported_with_a_flag() {
    assert_eq!(iam_replication_time(&Ctx::background()), (Timestamp::default(), false));
    let start = Timestamp::now();
    let origin = start.clone() + minutes(100);
    assert_eq!(iam_replication_time(&replicated(&origin, None)), (origin, true));
}

#[test]
fn a_replicated_record_brings_its_own_grants_and_none_may_lie_in_its_future() {
    let cache = cache_with_users(&["alice", "bob"]);
    let start = Timestamp::now();
    let origin = start.clone() + minutes(100);
    let early = start.clone() + minutes(95);
    let grants = HashMap::from([("alice".to_string(), early.clone())]);
    let (record, result) = cache.add_group_members(&replicated(&origin, Some(grants)), group(&[]), &names(&["alice", "bob"]));
    result.unwrap();
    assert_eq!(record.updated_at, origin, "a replicated record keeps the time of its origin");
    assert_eq!(record.member_grants["alice"], early);
    assert!(record.member_grants["bob"].is_zero(), "a member without a grant in the record is granted at the zero time");

    let future = HashMap::from([("alice".to_string(), origin.clone() + minutes(5))]);
    let (_, result) = cache.add_group_members(&replicated(&origin, Some(future)), group(&[]), &names(&["alice"]));
    assert!(s3lite_errkit::has(&result.unwrap_err(), &RequestError::InvalidArgument));
}

#[test]
fn a_replicated_grant_that_does_not_beat_a_boundary_is_skipped() {
    let cache = cache_with_users(&["alice", "bob"]);
    let start = Timestamp::now();
    let origin = start.clone() + minutes(100);
    let mut record = group(&[]);
    record.revoked_before = start.clone() + minutes(98);
    let grants = HashMap::from([("alice".to_string(), start.clone() + minutes(90)), ("bob".to_string(), start.clone() + minutes(99))]);
    let (record, result) = cache.add_group_members(&replicated(&origin, Some(grants)), record, &names(&["alice", "bob"]));
    result.unwrap();
    assert_eq!(record.members, vec!["bob"], "alice was granted before the group boundary");

    // a grant older than the one the record already has changes nothing
    let mut existing = group(&["bob"]);
    existing.member_grants.insert("bob".to_string(), origin.clone());
    let grants = HashMap::from([("bob".to_string(), start.clone() + minutes(99))]);
    let (kept, result) = cache.add_group_members(&replicated(&origin, Some(grants)), existing, &names(&["bob"]));
    result.unwrap();
    assert_eq!(kept.member_grants["bob"], origin);
}

#[test]
fn a_replicated_record_without_grants_cannot_prove_a_grant_after_a_revocation() {
    let mut cache = cache_with_users(&["fresh", "revoked", "known", "deleted"]);
    let start = Timestamp::now();
    let origin = start.clone() + minutes(100);
    cache.iam_users_map.get_mut("revoked").unwrap().revoked_before = start.clone() + minutes(99);
    cache.revisions = Some(Arc::new(Default::default()));
    cache.revisions.as_ref().unwrap().observe(&get_user_identity_path("deleted", REG_USER), &tombstone());
    let mut record = group(&["known"]);
    record.updated_at = origin.clone();
    let (record, result) = cache.add_group_members(&replicated(&origin, None), record, &names(&["fresh", "revoked", "known", "deleted"]));
    result.unwrap();
    assert_eq!(record.members, vec!["fresh", "known"], "the revoked, the deleted and the present ones are skipped, a fresh one is granted");
    assert_eq!(record.member_grants["fresh"], origin);

    // a group that has a boundary of its own cannot prove it either
    let mut bounded = group(&[]);
    bounded.revoked_before = start.clone() + minutes(97);
    let (bounded, result) = cache.add_group_members(&replicated(&origin, None), bounded, &names(&["fresh"]));
    result.unwrap();
    assert!(bounded.members.is_empty());
}

#[test]
fn a_group_deleted_in_the_revision_index_is_no_group_of_the_user() {
    let mut cache = cache_with_users(&["alice"]);
    cache.revisions = Some(Arc::new(Default::default()));
    cache.iam_groups_map.insert("gone".to_string(), group(&["alice"]));
    cache.iam_groups_map.insert("kept".to_string(), group(&["alice"]));
    cache.build_user_group_memberships();
    cache.revisions.as_ref().unwrap().observe(&get_group_info_path("gone"), &tombstone());
    assert_eq!(cache.effective_user_groups("alice"), vec!["kept"]);

    // a revision that revokes everything before a later time also revokes the old grant of the member
    let boundary = serde_json::to_vec(&IamRevision { revoked_before: Timestamp::now() + minutes(5), ..Default::default() }).unwrap();
    cache.revisions.as_ref().unwrap().observe(&get_group_info_path("kept"), &boundary);
    assert!(cache.effective_user_groups("alice").is_empty());
}

#[tokio::test]
async fn the_policies_of_several_groups_come_from_the_cache_first() {
    let loader = FakeLoader { sys: SRV_USERS_SYS_TYPE.to_string(), ..Default::default() };
    let mut cache = with_index();
    cache.iam_groups_map.insert("devs".to_string(), group(&[]));
    let mut off = group(&[]);
    off.status = STATUS_DISABLED.to_string();
    cache.iam_groups_map.insert("off".to_string(), off);
    cache.iam_group_policy_map.insert("devs".to_string(), new_mapped_policy("readwrite"));
    cache.iam_group_policy_map.insert("off".to_string(), new_mapped_policy("diag"));
    let policies = cache.policy_db_get_groups(&loader, false, &names(&["devs", "off", "unknown"])).await.unwrap();
    assert_eq!(policies, vec!["readwrite"], "a disabled or unknown group contributes nothing under the internal IDP");
    assert!(loader.loads.lock().unwrap().is_empty());
}

#[tokio::test]
async fn without_cached_policies_a_user_policy_stops_the_fallback_and_otherwise_every_group_is_loaded() {
    let mut loader = FakeLoader { sys: LDAP_USERS_SYS_TYPE.to_string(), ..Default::default() };
    loader.group_policies.insert("devs".to_string(), new_mapped_policy("readwrite"));
    let cache = with_index();
    let groups = names(&["devs", "ops"]);
    assert!(cache.policy_db_get_groups(&loader, true, &groups).await.unwrap().is_empty(), "the user policy is enough");
    assert!(loader.loads.lock().unwrap().is_empty());

    let policies = cache.policy_db_get_groups(&loader, false, &groups).await.unwrap();
    assert_eq!(policies, vec!["readwrite"], "ops has no mapping, which is no error");
    assert_eq!(loader.loads.lock().unwrap().len(), 2);

    loader.fail_with = Some(|| anyhow::anyhow!("storage offline"));
    let error = cache.policy_db_get_groups(&loader, false, &names(&["fresh"])).await.unwrap_err();
    assert!(error.to_string().contains("storage offline"), "{error}");
}

// ----------------------------------------------------------------------------------------------------------------
// policy resolution of users: the mappings the cache does not hold yet, invalid users, the group memberships
// ----------------------------------------------------------------------------------------------------------------
fn srv_loader() -> FakeLoader {
    FakeLoader { sys: SRV_USERS_SYS_TYPE.to_string(), ..Default::default() }
}

#[tokio::test]
async fn a_user_mapping_the_cache_does_not_hold_is_loaded_for_the_user_or_for_its_sts_accounts() {
    let mut loader = srv_loader();
    loader.user_policies.insert("bob".to_string(), new_mapped_policy("readonly"));
    loader.sts_policies.insert("carol".to_string(), new_mapped_policy("diag"));
    let mut cache = with_index();
    cache.iam_users_map.insert("bob".to_string(), user("bob"));
    cache.iam_users_map.insert("carol".to_string(), user("carol"));
    let (policies, _) = cache.policy_db_get(&loader, "bob", false, false).await.unwrap();
    assert_eq!(policies, vec!["readonly"]);
    let (policies, _) = cache.policy_db_get(&loader, "carol", false, false).await.unwrap();
    assert_eq!(policies, vec!["diag"], "the parent of an STS account is looked up in the STS mappings");
    let loads = loader.loads.lock().unwrap().clone();
    assert!(loads.contains(&"policy bob group=false type=0".to_string()) && loads.contains(&"policy carol group=false type=1".to_string()), "{loads:?}");
}

#[tokio::test]
async fn a_user_that_is_not_valid_gets_no_policy() {
    let loader = srv_loader();
    let mut cache = with_index();
    let mut off = user("alice");
    off.credentials.status = s3lite_auth::auth::ACCOUNT_OFF.to_string();
    cache.iam_users_map.insert("alice".to_string(), off);
    cache.iam_user_policy_map.insert("alice".to_string(), new_mapped_policy("readwrite"));
    let (policies, updated) = cache.policy_db_get(&loader, "alice", false, false).await.unwrap();
    assert!(policies.is_empty() && updated.is_zero());
}

#[tokio::test]
async fn the_memberships_of_the_cache_add_the_policies_of_the_groups_unless_one_is_disabled() {
    let loader = srv_loader();
    let mut cache = with_index();
    for name in ["alice", "bob"] {
        cache.iam_users_map.insert(name.to_string(), user(name));
        cache.iam_user_policy_map.insert(name.to_string(), new_mapped_policy("readonly"));
    }
    cache.iam_groups_map.insert("devs".to_string(), group(&["alice"]));
    let mut off = group(&["bob"]);
    off.status = STATUS_DISABLED.to_string();
    cache.iam_groups_map.insert("off".to_string(), off);
    cache.iam_group_policy_map.insert("devs".to_string(), new_mapped_policy("readwrite"));
    cache.build_user_group_memberships();

    let (mut policies, _) = cache.policy_db_get(&loader, "alice", false, false).await.unwrap();
    policies.sort();
    assert_eq!(policies, vec!["readonly", "readwrite"]);
    let (policies, updated) = cache.policy_db_get(&loader, "bob", false, false).await.unwrap();
    assert!(policies.is_empty() && updated.is_zero(), "a member of a disabled group is denied");
}

#[tokio::test]
async fn under_ldap_a_group_is_never_disabled_and_a_revoked_sts_mapping_gives_nothing() {
    let mut loader = FakeLoader { sys: LDAP_USERS_SYS_TYPE.to_string(), ..Default::default() };
    loader.group_policies.insert("devs".to_string(), new_mapped_policy("readwrite"));
    loader.sts_policies.insert("uid=bob".to_string(), new_mapped_policy("consoleAdmin"));
    let cache = with_index();
    let (policies, _) = cache.policy_db_get(&loader, "devs", true, false).await.unwrap();
    assert_eq!(policies, vec!["readwrite"]);

    cache.revisions.as_ref().unwrap().observe(&get_mapped_policy_path("uid=bob", STS_USER, false), &tombstone());
    let (policies, updated) = cache.policy_db_get(&loader, "uid=bob", false, false).await.unwrap();
    assert!(policies.is_empty() && updated.is_zero(), "the persisted deletion of the mapping wins over the loaded one");
}

#[tokio::test]
async fn a_group_the_store_cannot_deliver_is_no_such_group() {
    let loader = FakeLoader { sys: SRV_USERS_SYS_TYPE.to_string(), lenient_groups: true, ..Default::default() };
    let cache = with_index();
    let error = cache.policy_db_get(&loader, "ghost", true, false).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchGroup));
}

#[test]
fn a_temporary_service_account_is_stored_with_the_regular_users_and_has_no_disabled_parent() {
    let mut cache = new_iam_cache();
    let mut service = session_of("alice");
    service.credentials.claims.insert("sa-policy".to_string(), serde_json::json!("inherited"));
    let claims = |identity: &UserIdentity| -> anyhow::Result<s3lite_auth::jwt::MapClaims> {
        let mut claims = s3lite_auth::jwt::MapClaims { access_key: identity.credentials.access_key.clone(), ..Default::default() };
        claims.map_claims.insert("sa-policy".to_string(), serde_json::json!("inherited"));
        Ok(claims)
    };
    cache.update_user_with_claims("svc", service.clone(), &claims).unwrap();
    assert!(cache.iam_users_map.contains_key("svc") && cache.iam_sts_accounts_map.is_empty());

    let mut parent = user("alice");
    parent.credentials.status = s3lite_auth::auth::ACCOUNT_OFF.to_string();
    cache.iam_users_map.insert("alice".to_string(), parent);
    assert!(!cache.parent_disabled(&service.credentials), "only a temporary credential that is no service account depends on its parent");
}

#[test]
fn a_member_that_is_no_longer_allowed_gets_a_new_grant_when_it_is_added_again() {
    let mut cache = cache_with_users(&["alice"]);
    let revoked = Timestamp::now() + minutes(5);
    cache.iam_users_map.get_mut("alice").unwrap().revoked_before = revoked.clone();
    let record = group(&["alice"]);
    let (record, result) = cache.add_group_members(&Ctx::background(), record, &names(&["alice"]));
    result.unwrap();
    assert!(record.member_grants["alice"].is_after(&revoked), "the present member was revoked: the grant is issued anew");
}

#[test]
fn a_member_is_allowed_by_the_revocation_of_the_user_and_the_boundary_of_the_group() {
    let mut cache = cache_with_users(&["alice"]);
    let start = Timestamp::now();
    let (early, middle, late) = (start.clone() + minutes(10), start.clone() + minutes(20), start + minutes(30));
    cache.iam_users_map.get_mut("alice").unwrap().revoked_before = middle.clone();
    let mut record = group(&["alice"]);
    record.member_grants.insert("alice".to_string(), early.clone());
    assert!(cache.effective_group_members(&record).is_empty(), "granted before the revocation of the user");
    record.member_grants.insert("alice".to_string(), late.clone());
    assert_eq!(cache.effective_group_members(&record), vec!["alice"]);
    record.revoked_before = late.clone();
    assert!(cache.effective_group_members(&record).is_empty(), "granted before the boundary of the group");
    record.revoked_before = middle;
    assert_eq!(cache.effective_group_members(&record), vec!["alice"]);
}

// ----------------------------------------------------------------------------------------------------------------
// a store that fails: the error of every load reaches the caller
// ----------------------------------------------------------------------------------------------------------------
fn offline() -> anyhow::Error {
    anyhow::anyhow!("storage offline")
}

#[tokio::test]
async fn a_load_that_fails_is_the_error_of_the_policy_lookup_wherever_the_lookup_loads() {
    // an internal user whose own mapping is not cached
    let loader = FakeLoader { sys: SRV_USERS_SYS_TYPE.to_string(), fail_with: Some(offline), ..Default::default() };
    let mut cache = with_index();
    cache.iam_users_map.insert("bob".to_string(), user("bob"));
    assert!(cache.policy_db_get(&loader, "bob", false, false).await.unwrap_err().to_string().contains("storage offline"));

    // an internal user of a group (by the credentials) whose mapping is not cached
    let mut grouped = user("alice");
    grouped.credentials.groups = vec!["devs".to_string()];
    cache.iam_users_map.insert("alice".to_string(), grouped);
    cache.iam_user_policy_map.insert("alice".to_string(), new_mapped_policy("readonly"));
    cache.iam_groups_map.insert("devs".to_string(), group(&["alice"]));
    assert!(cache.policy_db_get(&loader, "alice", false, false).await.unwrap_err().to_string().contains("storage offline"));

    // an LDAP user
    let ldap = FakeLoader { sys: LDAP_USERS_SYS_TYPE.to_string(), fail_with: Some(offline), ..Default::default() };
    assert!(cache.policy_db_get(&ldap, "uid=bob", false, false).await.unwrap_err().to_string().contains("storage offline"));

    // a user of the memberships of the cache whose group mapping is not cached
    let mut members = with_index();
    members.iam_users_map.insert("carol".to_string(), user("carol"));
    members.iam_user_policy_map.insert("carol".to_string(), new_mapped_policy("readonly"));
    members.iam_groups_map.insert("ops".to_string(), group(&["carol"]));
    members.build_user_group_memberships();
    assert!(members.policy_db_get(&loader, "carol", false, false).await.unwrap_err().to_string().contains("storage offline"));
}

#[tokio::test]
async fn the_sts_mapping_of_a_parent_user_that_cannot_be_loaded_is_an_error_too() {
    let loader = FakeLoader { sys: SRV_USERS_SYS_TYPE.to_string(), fail_sts: true, ..Default::default() };
    let mut cache = with_index();
    cache.iam_users_map.insert("dave".to_string(), user("dave"));
    let error = cache.policy_db_get(&loader, "dave", false, false).await.unwrap_err();
    assert!(error.to_string().contains("sts store offline"), "{error}");
}

#[tokio::test]
async fn a_ldap_user_in_a_group_of_the_cache_gets_the_policies_of_the_group() {
    let mut loader = FakeLoader { sys: LDAP_USERS_SYS_TYPE.to_string(), ..Default::default() };
    loader.sts_policies.insert("uid=bob".to_string(), new_mapped_policy("readonly"));
    let mut cache = with_index();
    let mut off = group(&["uid=bob"]);
    off.status = STATUS_DISABLED.to_string();
    cache.iam_groups_map.insert("devs".to_string(), off);
    cache.iam_group_policy_map.insert("devs".to_string(), new_mapped_policy("readwrite"));
    cache.build_user_group_memberships();
    let (mut policies, _) = cache.policy_db_get(&loader, "uid=bob", false, false).await.unwrap();
    policies.sort();
    assert_eq!(policies, vec!["readonly", "readwrite"], "under LDAP the status of a group is not looked at");
}

#[test]
fn a_member_whose_user_was_deleted_is_no_member() {
    let mut cache = cache_with_users(&["gone", "kept"]);
    cache.revisions = Some(Arc::new(Default::default()));
    cache.revisions.as_ref().unwrap().observe(&get_user_identity_path("gone", REG_USER), &tombstone());
    assert_eq!(cache.effective_group_members(&group(&["gone", "kept"])), vec!["kept"]);
}
