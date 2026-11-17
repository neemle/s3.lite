//! `iamCache`: the in-memory IAM data behind `IAMStorageAPI::cacheLock`, its membership maps and policy resolution.
use s3lite_time::Timestamp;
use s3lite_auth::jwt::MapClaims;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::iam_cache::{iamCache, iamMappingLoader, newIamCache};
use s3lite_types::domain::types::IamError;
use s3lite_types::reloc::iam::{
    getMappedPolicyPath, newMappedPolicy, regUser, statusDisabled, statusEnabled, stsUser, GroupInfo, LDAPUsersSysType, MappedPolicy, MappedPolicyMap, SrvUsersSysType,
    UserIdentity,
};
use std::collections::HashMap;
use std::sync::Mutex;

fn group(members: &[&str]) -> GroupInfo {
    GroupInfo { Version: 1, Status: statusEnabled.to_string(), Members: members.iter().map(std::string::ToString::to_string).collect(), ..Default::default() }
}

fn user(access: &str) -> UserIdentity {
    let mut u = UserIdentity::default();
    u.Credentials.AccessKey = access.to_string();
    u.Credentials.SecretKey = "a-secret-key-123".to_string();
    u
}

fn member_groups(c: &iamCache, member: &str) -> Vec<String> {
    let mut v = c.iamUserGroupMemberships.get(member).map(s3lite_s3client::set::StringSet::ToSlice).unwrap_or_default();
    v.sort();
    v
}

#[test]
fn the_membership_map_is_built_from_the_groups() {
    let mut c = newIamCache();
    c.iamGroupsMap.insert("g1".to_string(), group(&["alice", "bob"]));
    c.iamGroupsMap.insert("g2".to_string(), group(&["alice"]));
    c.buildUserGroupMemberships();
    assert_eq!(member_groups(&c, "alice"), vec!["g1", "g2"]);
    assert_eq!(member_groups(&c, "bob"), vec!["g1"]);
    assert!(member_groups(&c, "carol").is_empty());

    c.removeGroupFromMembershipsMap("g1");
    assert_eq!(member_groups(&c, "alice"), vec!["g2"]);
    assert!(member_groups(&c, "bob").is_empty(), "the member stays known but belongs to no group");
    c.removeGroupFromMembershipsMap("never-existed");
    assert_eq!(member_groups(&c, "alice"), vec!["g2"]);

    c.updateGroupMembershipsMap("g3", None);
    assert!(c.iamUserGroupMemberships.get("g3").is_none(), "a deleted group (no info) adds nothing");
    c.updateGroupMembershipsMap("g3", Some(&group(&["bob"])));
    assert_eq!(member_groups(&c, "bob"), vec!["g3"]);
}

#[test]
fn a_member_granted_before_the_group_boundary_is_not_a_member() {
    let mut c = newIamCache();
    let boundary = Timestamp::now();
    let later = boundary + std::time::Duration::from_mins(1);
    let mut g = group(&["old", "new"]);
    g.RevokedBefore = boundary;
    g.MemberGrants.insert("new".to_string(), later);
    c.iamGroupsMap.insert("g".to_string(), g.clone());
    c.buildUserGroupMemberships();
    assert!(member_groups(&c, "old").is_empty(), "no grant time after the boundary: revoked");
    assert_eq!(member_groups(&c, "new"), vec!["g"]);
    assert_eq!(c.effectiveGroupMembers(&g), vec!["new"]);
}

#[test]
fn effective_groups_follow_the_cache_and_ignore_deleted_groups() {
    let mut c = newIamCache();
    c.iamGroupsMap.insert("g1".to_string(), group(&["alice"]));
    c.iamGroupsMap.insert("g2".to_string(), group(&["alice"]));
    c.buildUserGroupMemberships();
    let mut groups = c.effectiveUserGroups("alice");
    groups.sort();
    assert_eq!(groups, vec!["g1", "g2"]);
    c.iamGroupsMap.remove("g2");
    assert_eq!(c.effectiveUserGroups("alice"), vec!["g1"], "a membership whose group is gone does not count");
    assert!(c.effectiveUserGroups("nobody").is_empty());
}

fn claims_for(access: &str) -> MapClaims {
    let mut c = MapClaims { AccessKey: access.to_string(), ..Default::default() };
    c.MapClaims.insert("sub".to_string(), serde_json::json!(access));
    c
}

#[test]
fn a_user_without_a_session_token_is_stored_without_asking_for_claims() {
    let mut c = newIamCache();
    let never: &dyn Fn(&UserIdentity) -> anyhow::Result<MapClaims> = &|_| panic!("claims must not be extracted for a plain user");
    assert!(c.updatedAt.is_zero());
    c.updateUserWithClaims("alice", user("alice"), never).unwrap();
    assert!(c.iamUsersMap.contains_key("alice"));
    assert!(c.iamSTSAccountsMap.is_empty());
    assert!(!c.updatedAt.is_zero(), "the cache records when it changed");
}

#[test]
fn a_temporary_user_gets_its_claims_from_the_injected_extractor_and_lands_in_the_sts_map() {
    let mut c = newIamCache();
    let seen = Mutex::new(Vec::new());
    let extract = |u: &UserIdentity| -> anyhow::Result<MapClaims> {
        seen.lock().unwrap().push(u.Credentials.AccessKey.clone());
        Ok(claims_for(&u.Credentials.AccessKey))
    };
    let mut u = user("tmp-key");
    u.Credentials.SessionToken = "tok".to_string();
    u.Credentials.Expiration = Timestamp::now() + std::time::Duration::from_hours(1);
    c.updateUserWithClaims("tmp-key", u, &extract).unwrap();
    assert_eq!(*seen.lock().unwrap(), vec!["tmp-key"]);
    assert!(c.iamSTSAccountsMap.contains_key("tmp-key"));
    assert!(c.iamUsersMap.is_empty());
    assert_eq!(c.iamSTSAccountsMap["tmp-key"].Credentials.Claims.get("sub").and_then(|v| v.as_str()), Some("tmp-key"));
}

#[test]
fn an_extractor_failure_leaves_the_cache_untouched() {
    let mut c = newIamCache();
    let failing = |_: &UserIdentity| -> anyhow::Result<MapClaims> { Err(anyhow::anyhow!("token signing key unavailable")) };
    let mut u = user("svc");
    u.Credentials.SessionToken = "tok".to_string();
    let err = c.updateUserWithClaims("svc", u, &failing).unwrap_err();
    assert_eq!(err.to_string(), "token signing key unavailable");
    assert!(c.iamUsersMap.is_empty() && c.iamSTSAccountsMap.is_empty());
    assert!(c.updatedAt.is_zero());
}

// ----------------------------------------------------------------------------------------------------------------
// policy resolution through the loader port
// ----------------------------------------------------------------------------------------------------------------
#[derive(Default)]
struct FakeLoader {
    sys: String,
    groups: HashMap<String, GroupInfo>,
    group_policies: HashMap<String, MappedPolicy>,
    user_policies: HashMap<String, MappedPolicy>,
    sts_policies: HashMap<String, MappedPolicy>,
    fail_with: Option<fn() -> anyhow::Error>,
    loads: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl iamMappingLoader for FakeLoader {
    fn getUsersSysType(&self) -> String {
        self.sys.clone()
    }
    async fn loadGroup(&self, _: &Ctx, group: &str, m: &mut HashMap<String, GroupInfo>) -> anyhow::Result<()> {
        self.loads.lock().unwrap().push(format!("group {group}"));
        match self.groups.get(group) {
            Some(g) => {
                m.insert(group.to_string(), g.clone());
                Ok(())
            }
            None => Err(anyhow::Error::new(IamError::NoSuchGroup)),
        }
    }
    async fn loadMappedPolicy(&self, _: &Ctx, name: &str, userType: i64, isGroup: bool, m: &MappedPolicyMap) -> anyhow::Result<()> {
        self.loads.lock().unwrap().push(format!("policy {name} group={isGroup} type={userType}"));
        if let Some(f) = self.fail_with {
            return Err(f());
        }
        let src = if isGroup {
            &self.group_policies
        } else if userType == stsUser {
            &self.sts_policies
        } else {
            &self.user_policies
        };
        match src.get(name) {
            Some(mp) => {
                m.insert(name.to_string(), mp.clone());
                Ok(())
            }
            None => Err(anyhow::Error::new(IamError::NoSuchPolicy)),
        }
    }
}

fn with_index() -> iamCache {
    let mut c = newIamCache();
    c.revisions = Some(std::sync::Arc::new(Default::default()));
    c
}

#[tokio::test]
async fn a_group_resolves_to_its_cached_mapping_or_loads_it_once() {
    let mut loader = FakeLoader { sys: SrvUsersSysType.to_string(), ..Default::default() };
    loader.groups.insert("devs".to_string(), group(&["alice"]));
    loader.group_policies.insert("devs".to_string(), newMappedPolicy("readwrite,diag"));
    let c = with_index();
    let (policies, updated) = c.policyDBGet(&loader, "devs", true, false).await.unwrap();
    assert_eq!(policies, vec!["readwrite", "diag"]);
    assert!(!updated.is_zero());
    assert_eq!(*loader.loads.lock().unwrap(), vec!["group devs", "policy devs group=true type=0"]);
    // the mapping is cached now: no further policy load
    let (again, _) = c.policyDBGet(&loader, "devs", true, false).await.unwrap();
    assert_eq!(again, policies);
    assert_eq!(loader.loads.lock().unwrap().len(), 3, "only the group (not memoized) is read again");
}

#[tokio::test]
async fn an_unknown_group_is_an_error_and_a_disabled_group_has_no_policy() {
    let loader = FakeLoader { sys: SrvUsersSysType.to_string(), ..Default::default() };
    let c = with_index();
    let err = c.policyDBGet(&loader, "ghost", true, false).await.unwrap_err();
    assert!(s3lite_errkit::has(&err, &IamError::NoSuchGroup));

    let mut c = with_index();
    let mut g = group(&["alice"]);
    g.Status = statusDisabled.to_string();
    c.iamGroupsMap.insert("off".to_string(), g);
    c.iamGroupPolicyMap.insert("off".to_string(), newMappedPolicy("readwrite"));
    let (policies, updated) = c.policyDBGet(&loader, "off", true, false).await.unwrap();
    assert!(policies.is_empty() && updated.is_zero(), "denied: a disabled group contributes nothing");
}

#[tokio::test]
async fn a_present_policy_stops_the_fallback_load_for_a_group() {
    let mut loader = FakeLoader { sys: SrvUsersSysType.to_string(), ..Default::default() };
    loader.group_policies.insert("devs".to_string(), newMappedPolicy("readwrite"));
    let mut c = with_index();
    c.iamGroupsMap.insert("devs".to_string(), group(&[]));
    let (policies, _) = c.policyDBGet(&loader, "devs", true, true).await.unwrap();
    assert!(policies.is_empty());
    assert!(loader.loads.lock().unwrap().is_empty(), "the caller said a policy is present: nothing is loaded");
}

#[tokio::test]
async fn a_loader_failure_other_than_no_such_policy_is_returned() {
    let mut loader = FakeLoader { sys: SrvUsersSysType.to_string(), fail_with: Some(|| anyhow::anyhow!("storage offline")), ..Default::default() };
    let mut c = with_index();
    c.iamGroupsMap.insert("devs".to_string(), group(&[]));
    let err = c.policyDBGet(&loader, "devs", true, false).await.unwrap_err();
    assert_eq!(err.to_string(), "storage offline");
    loader.fail_with = Some(|| anyhow::Error::new(IamError::NoSuchPolicy));
    let (policies, _) = c.policyDBGet(&loader, "devs", true, false).await.unwrap();
    assert!(policies.is_empty(), "no such policy just means the group has none");
}

#[tokio::test]
async fn a_user_collects_its_own_policies_and_those_of_its_groups() {
    let loader = FakeLoader { sys: SrvUsersSysType.to_string(), ..Default::default() };
    let mut c = with_index();
    let mut u = user("alice");
    u.Credentials.Groups = vec!["devs".to_string()];
    c.iamUsersMap.insert("alice".to_string(), u);
    c.iamGroupsMap.insert("devs".to_string(), group(&["alice"]));
    c.iamUserPolicyMap.insert("alice".to_string(), newMappedPolicy("readonly"));
    c.iamGroupPolicyMap.insert("devs".to_string(), newMappedPolicy("readwrite,readonly"));
    let (mut policies, _) = c.policyDBGet(&loader, "alice", false, false).await.unwrap();
    policies.sort();
    assert_eq!(policies, vec!["readonly", "readwrite"], "duplicates between user and group collapse");
}

#[tokio::test]
async fn a_user_in_a_disabled_group_gets_nothing() {
    let loader = FakeLoader { sys: SrvUsersSysType.to_string(), ..Default::default() };
    let mut c = with_index();
    let mut u = user("alice");
    u.Credentials.Groups = vec!["off".to_string()];
    c.iamUsersMap.insert("alice".to_string(), u);
    let mut g = group(&["alice"]);
    g.Status = statusDisabled.to_string();
    c.iamGroupsMap.insert("off".to_string(), g);
    c.iamUserPolicyMap.insert("alice".to_string(), newMappedPolicy("readwrite"));
    let (policies, _) = c.policyDBGet(&loader, "alice", false, false).await.unwrap();
    assert!(policies.is_empty());
}

#[tokio::test]
async fn ldap_users_resolve_through_the_sts_mapping_only() {
    let mut loader = FakeLoader { sys: LDAPUsersSysType.to_string(), ..Default::default() };
    loader.sts_policies.insert("uid=bob".to_string(), newMappedPolicy("consoleAdmin"));
    let c = with_index();
    let (policies, updated) = c.policyDBGet(&loader, "uid=bob", false, false).await.unwrap();
    assert_eq!(policies, vec!["consoleAdmin"]);
    assert!(!updated.is_zero());
    assert_eq!(*loader.loads.lock().unwrap(), vec!["policy uid=bob group=false type=1"]);
}

#[test]
fn a_cache_without_a_revision_index_does_not_panic_on_a_lookup() {
    // Go calls mappingAllowed on a nil *iamRevisionIndex, which answers from the mapping alone; the port used to
    // unwrap the missing index and panic for any cache that was not populated through a store.
    let c = newIamCache();
    c.iamUserPolicyMap.insert("alice".to_string(), newMappedPolicy("readonly"));
    let (mp, ok) = c.cachedMappedPolicy("alice", regUser, false);
    assert!(ok);
    assert_eq!(mp.toSlice(), vec!["readonly"]);

    let mut deleted = newMappedPolicy("readonly");
    deleted.Deleted = true;
    c.iamUserPolicyMap.insert("bob".to_string(), deleted);
    let (mp, ok) = c.cachedMappedPolicy("bob", regUser, false);
    assert!(!ok && mp.toSlice().is_empty(), "a deleted mapping never applies");
    assert!(!c.cachedMappedPolicy("absent", regUser, false).1);
}

#[test]
fn the_revision_index_vetoes_a_deleted_mapping_record() {
    let c = with_index();
    c.iamGroupPolicyMap.insert("devs".to_string(), newMappedPolicy("readwrite"));
    assert!(c.cachedMappedPolicy("devs", regUser, true).1, "an empty index revokes nothing");
    // the persisted tombstone of the mapping record outlives the cached entry
    let path = getMappedPolicyPath("devs", regUser, true);
    c.revisions.as_ref().unwrap().observe(&path, br#"{"deleted":true}"#);
    let (mp, ok) = c.cachedMappedPolicy("devs", regUser, true);
    assert!(!ok && mp.toSlice().is_empty());
    // the same mapping name as a user is a different record and stays valid
    c.iamUserPolicyMap.insert("devs".to_string(), newMappedPolicy("readonly"));
    assert!(c.cachedMappedPolicy("devs", regUser, false).1);
}

// ----------------------------------------------------------------------------------------------------------------
// a session of a disabled parent user

fn session_of(parent: &str) -> UserIdentity {
    let mut u = user("sts-key");
    u.Credentials.ParentUser = parent.to_string();
    u.Credentials.SessionToken = "tok".to_string();
    u.Credentials.Expiration = Timestamp::now() + std::time::Duration::from_hours(1);
    u
}

#[test]
fn a_session_of_a_disabled_parent_is_dead_until_the_parent_is_enabled_again() {
    let mut c = newIamCache();
    let mut parent = user("stsu");
    c.iamUsersMap.insert("stsu".to_string(), parent.clone());
    let session = session_of("stsu");
    assert!(!c.parentDisabled(&session.Credentials));

    parent.Credentials.Status = s3lite_auth::auth::AccountOff.to_string();
    c.iamUsersMap.insert("stsu".to_string(), parent.clone());
    assert!(c.parentDisabled(&session.Credentials));

    parent.Credentials.Status = s3lite_auth::auth::AccountOn.to_string();
    c.iamUsersMap.insert("stsu".to_string(), parent);
    assert!(!c.parentDisabled(&session.Credentials));
}

#[test]
fn only_a_session_of_a_known_internal_user_can_have_a_disabled_parent() {
    let mut c = newIamCache();
    let mut off = user("stsu");
    off.Credentials.Status = s3lite_auth::auth::AccountOff.to_string();
    c.iamUsersMap.insert("stsu".to_string(), off);
    assert!(!c.parentDisabled(&session_of("ldap-user").Credentials), "a parent that is not an internal user");
    let mut not_a_session = session_of("stsu");
    not_a_session.Credentials.SessionToken.clear();
    assert!(!c.parentDisabled(&not_a_session.Credentials), "an access key of the user is judged by its own status");
}
