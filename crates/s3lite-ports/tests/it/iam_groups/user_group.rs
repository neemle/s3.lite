use crate::iam_cache::{FakeLoader, group, session_of, user, with_index};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::iam_cache::{
    IamCache, IamGroupGrants, IamRecordBoundary, IamReplicationAt, iam_replication_time,
    new_iam_cache,
};
use s3lite_time::Timestamp;
use s3lite_types::domain::types::{IamError, RequestError};
use s3lite_types::reloc::iam::{
    IamRevision, LDAP_USERS_SYS_TYPE, REG_USER, SRV_USERS_SYS_TYPE, STATUS_DISABLED, STS_USER,
    UserIdentity, get_group_info_path, get_mapped_policy_path, get_user_identity_path,
    new_mapped_policy,
};
use std::collections::HashMap;
use std::sync::Arc;
use crate::iam_groups::user_grant::{cache_with_users, minutes, names, srv_loader, tombstone};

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
