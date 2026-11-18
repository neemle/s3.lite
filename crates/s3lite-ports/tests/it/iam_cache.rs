//! `iamCache`: the in-memory IAM data behind `IAMStorageAPI::cacheLock`, its membership maps and policy resolution.
use s3lite_time::Timestamp;
use s3lite_auth::jwt::MapClaims;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::iam_cache::{IamCache, IamMappingLoader, new_iam_cache};
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_types::domain::types::IamError;
use s3lite_types::reloc::iam::{
    get_mapped_policy_path, new_mapped_policy, REG_USER, STATUS_DISABLED, STATUS_ENABLED, STS_USER, GroupInfo, LDAP_USERS_SYS_TYPE, MappedPolicy, MappedPolicyMap, SRV_USERS_SYS_TYPE,
    UserIdentity,
};
use std::collections::HashMap;
use std::sync::Mutex;

pub(crate) fn group(members: &[&str]) -> GroupInfo {
    GroupInfo { version: 1, status: STATUS_ENABLED.to_string(), members: members.iter().map(std::string::ToString::to_string).collect(), ..Default::default() }
}

pub(crate) fn user(access: &str) -> UserIdentity {
    let mut u = UserIdentity::default();
    u.credentials.access_key = access.to_string();
    u.credentials.secret_key = "a-secret-key-123".to_string();
    u
}

fn member_groups(c: &IamCache, member: &str) -> Vec<String> {
    let mut v = c.iam_user_group_memberships.get(member).map(s3lite_s3client::set::StringSet::to_slice).unwrap_or_default();
    v.sort();
    v
}

#[test]
fn the_membership_map_is_built_from_the_groups() {
    let mut c = new_iam_cache();
    c.iam_groups_map.insert("g1".to_string(), group(&["alice", "bob"]));
    c.iam_groups_map.insert("g2".to_string(), group(&["alice"]));
    c.build_user_group_memberships();
    assert_eq!(member_groups(&c, "alice"), vec!["g1", "g2"]);
    assert_eq!(member_groups(&c, "bob"), vec!["g1"]);
    assert!(member_groups(&c, "carol").is_empty());

    c.remove_group_from_memberships_map("g1");
    assert_eq!(member_groups(&c, "alice"), vec!["g2"]);
    assert!(member_groups(&c, "bob").is_empty(), "the member stays known but belongs to no group");
    c.remove_group_from_memberships_map("never-existed");
    assert_eq!(member_groups(&c, "alice"), vec!["g2"]);

    c.update_group_memberships_map("g3", None);
    assert!(c.iam_user_group_memberships.get("g3").is_none(), "a deleted group (no info) adds nothing");
    c.update_group_memberships_map("g3", Some(&group(&["bob"])));
    assert_eq!(member_groups(&c, "bob"), vec!["g3"]);
}

#[test]
fn a_member_granted_before_the_group_boundary_is_not_a_member() {
    let mut c = new_iam_cache();
    let boundary = Timestamp::now();
    let later = boundary + std::time::Duration::from_mins(1);
    let mut g = group(&["old", "new"]);
    g.revoked_before = boundary;
    g.member_grants.insert("new".to_string(), later);
    c.iam_groups_map.insert("g".to_string(), g.clone());
    c.build_user_group_memberships();
    assert!(member_groups(&c, "old").is_empty(), "no grant time after the boundary: revoked");
    assert_eq!(member_groups(&c, "new"), vec!["g"]);
    assert_eq!(c.effective_group_members(&g), vec!["new"]);
}

#[test]
fn effective_groups_follow_the_cache_and_ignore_deleted_groups() {
    let mut c = new_iam_cache();
    c.iam_groups_map.insert("g1".to_string(), group(&["alice"]));
    c.iam_groups_map.insert("g2".to_string(), group(&["alice"]));
    c.build_user_group_memberships();
    let mut groups = c.effective_user_groups("alice");
    groups.sort();
    assert_eq!(groups, vec!["g1", "g2"]);
    c.iam_groups_map.remove("g2");
    assert_eq!(c.effective_user_groups("alice"), vec!["g1"], "a membership whose group is gone does not count");
    assert!(c.effective_user_groups("nobody").is_empty());
}

fn claims_for(access: &str) -> MapClaims {
    let mut c = MapClaims { access_key: access.to_string(), ..Default::default() };
    c.map_claims.insert("sub".to_string(), serde_json::json!(access));
    c
}

#[test]
fn a_user_without_a_session_token_is_stored_without_asking_for_claims() {
    let mut c = new_iam_cache();
    let never: &dyn Fn(&UserIdentity) -> anyhow::Result<MapClaims> = &|_| panic!("claims must not be extracted for a plain user");
    assert!(c.updated_at.is_zero());
    c.update_user_with_claims("alice", user("alice"), never).unwrap();
    assert!(c.iam_users_map.contains_key("alice"));
    assert!(c.iam_sts_accounts_map.is_empty());
    assert!(!c.updated_at.is_zero(), "the cache records when it changed");
}

#[test]
fn a_temporary_user_gets_its_claims_from_the_injected_extractor_and_lands_in_the_sts_map() {
    let mut c = new_iam_cache();
    let seen = Mutex::new(Vec::new());
    let extract = |u: &UserIdentity| -> anyhow::Result<MapClaims> {
        seen.lock().unwrap().push(u.credentials.access_key.clone());
        Ok(claims_for(&u.credentials.access_key))
    };
    let mut u = user("tmp-key");
    u.credentials.session_token = "tok".to_string();
    u.credentials.expiration = Timestamp::now() + std::time::Duration::from_hours(1);
    c.update_user_with_claims("tmp-key", u, &extract).unwrap();
    assert_eq!(*seen.lock().unwrap(), vec!["tmp-key"]);
    assert!(c.iam_sts_accounts_map.contains_key("tmp-key"));
    assert!(c.iam_users_map.is_empty());
    assert_eq!(c.iam_sts_accounts_map["tmp-key"].credentials.claims.get("sub").and_then(|v| v.as_str()), Some("tmp-key"));
}

#[test]
fn an_extractor_failure_leaves_the_cache_untouched() {
    let mut c = new_iam_cache();
    let failing = |_: &UserIdentity| -> anyhow::Result<MapClaims> { Err(anyhow::anyhow!("token signing key unavailable")) };
    let mut u = user("svc");
    u.credentials.session_token = "tok".to_string();
    let error = c.update_user_with_claims("svc", u, &failing).unwrap_err();
    assert_eq!(error.to_string(), "token signing key unavailable");
    assert!(c.iam_users_map.is_empty() && c.iam_sts_accounts_map.is_empty());
    assert!(c.updated_at.is_zero());
}

// ----------------------------------------------------------------------------------------------------------------
// policy resolution through the loader port
// ----------------------------------------------------------------------------------------------------------------
#[derive(Default)]
pub(crate) struct FakeLoader {
    pub(crate) sys: String,
    pub(crate) groups: HashMap<String, GroupInfo>,
    pub(crate) group_policies: HashMap<String, MappedPolicy>,
    pub(crate) user_policies: HashMap<String, MappedPolicy>,
    pub(crate) sts_policies: HashMap<String, MappedPolicy>,
    pub(crate) fail_with: Option<fn() -> anyhow::Error>,
    /// `load_group` answers Ok for a group it does not have, without delivering it.
    pub(crate) lenient_groups: bool,
    /// Loading an STS mapping fails (the other loads work).
    pub(crate) fail_sts: bool,
    pub(crate) loads: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl IamMappingLoader for FakeLoader {
    fn get_users_sys_type(&self) -> String {
        self.sys.clone()
    }
    async fn load_group(&self, _: &Ctx, group: &str, map: &mut HashMap<String, GroupInfo>) -> anyhow::Result<()> {
        self.loads.lock().unwrap().push(format!("group {group}"));
        match self.groups.get(group) {
            Some(g) => {
                map.insert(group.to_string(), g.clone());
                Ok(())
            }
            None if self.lenient_groups => Ok(()),
            None => Err(anyhow::Error::new(IamError::NoSuchGroup)),
        }
    }
    async fn load_mapped_policy(&self, _: &Ctx, key: MappedPolicyKey<'_>, m: &MappedPolicyMap) -> anyhow::Result<()> {
        let MappedPolicyKey { name, user_type, is_group } = key;
        self.loads.lock().unwrap().push(format!("policy {name} group={is_group} type={user_type}"));
        if let Some(f) = self.fail_with {
            return Err(f());
        }
        if self.fail_sts && user_type == STS_USER {
            return Err(anyhow::anyhow!("sts store offline"));
        }
        let source = if is_group {
            &self.group_policies
        } else if user_type == STS_USER {
            &self.sts_policies
        } else {
            &self.user_policies
        };
        match source.get(name) {
            Some(mp) => {
                m.insert(name.to_string(), mp.clone());
                Ok(())
            }
            None => Err(anyhow::Error::new(IamError::NoSuchPolicy)),
        }
    }
}

pub(crate) fn with_index() -> IamCache {
    let mut c = new_iam_cache();
    c.revisions = Some(std::sync::Arc::new(Default::default()));
    c
}

#[tokio::test]
async fn a_group_resolves_to_its_cached_mapping_or_loads_it_once() {
    let mut loader = FakeLoader { sys: SRV_USERS_SYS_TYPE.to_string(), ..Default::default() };
    loader.groups.insert("devs".to_string(), group(&["alice"]));
    loader.group_policies.insert("devs".to_string(), new_mapped_policy("readwrite,diag"));
    let c = with_index();
    let (policies, updated) = c.policy_db_get(&loader, "devs", true, false).await.unwrap();
    assert_eq!(policies, vec!["readwrite", "diag"]);
    assert!(!updated.is_zero());
    assert_eq!(*loader.loads.lock().unwrap(), vec!["group devs", "policy devs group=true type=0"]);
    // the mapping is cached now: no further policy load
    let (again, _) = c.policy_db_get(&loader, "devs", true, false).await.unwrap();
    assert_eq!(again, policies);
    assert_eq!(loader.loads.lock().unwrap().len(), 3, "only the group (not memoized) is read again");
}

#[tokio::test]
async fn an_unknown_group_is_an_error_and_a_disabled_group_has_no_policy() {
    let loader = FakeLoader { sys: SRV_USERS_SYS_TYPE.to_string(), ..Default::default() };
    let c = with_index();
    let error = c.policy_db_get(&loader, "ghost", true, false).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchGroup));

    let mut c = with_index();
    let mut g = group(&["alice"]);
    g.status = STATUS_DISABLED.to_string();
    c.iam_groups_map.insert("off".to_string(), g);
    c.iam_group_policy_map.insert("off".to_string(), new_mapped_policy("readwrite"));
    let (policies, updated) = c.policy_db_get(&loader, "off", true, false).await.unwrap();
    assert!(policies.is_empty() && updated.is_zero(), "denied: a disabled group contributes nothing");
}

#[tokio::test]
async fn a_present_policy_stops_the_fallback_load_for_a_group() {
    let mut loader = FakeLoader { sys: SRV_USERS_SYS_TYPE.to_string(), ..Default::default() };
    loader.group_policies.insert("devs".to_string(), new_mapped_policy("readwrite"));
    let mut c = with_index();
    c.iam_groups_map.insert("devs".to_string(), group(&[]));
    let (policies, _) = c.policy_db_get(&loader, "devs", true, true).await.unwrap();
    assert!(policies.is_empty());
    assert!(loader.loads.lock().unwrap().is_empty(), "the caller said a policy is present: nothing is loaded");
}

#[tokio::test]
async fn a_loader_failure_other_than_no_such_policy_is_returned() {
    let mut loader = FakeLoader { sys: SRV_USERS_SYS_TYPE.to_string(), fail_with: Some(|| anyhow::anyhow!("storage offline")), ..Default::default() };
    let mut c = with_index();
    c.iam_groups_map.insert("devs".to_string(), group(&[]));
    let err = c.policy_db_get(&loader, "devs", true, false).await.unwrap_err();
    assert_eq!(err.to_string(), "storage offline");
    loader.fail_with = Some(|| anyhow::Error::new(IamError::NoSuchPolicy));
    let (policies, _) = c.policy_db_get(&loader, "devs", true, false).await.unwrap();
    assert!(policies.is_empty(), "no such policy just means the group has none");
}

#[tokio::test]
async fn a_user_collects_its_own_policies_and_those_of_its_groups() {
    let loader = FakeLoader { sys: SRV_USERS_SYS_TYPE.to_string(), ..Default::default() };
    let mut c = with_index();
    let mut u = user("alice");
    u.credentials.groups = vec!["devs".to_string()];
    c.iam_users_map.insert("alice".to_string(), u);
    c.iam_groups_map.insert("devs".to_string(), group(&["alice"]));
    c.iam_user_policy_map.insert("alice".to_string(), new_mapped_policy("readonly"));
    c.iam_group_policy_map.insert("devs".to_string(), new_mapped_policy("readwrite,readonly"));
    let (mut policies, _) = c.policy_db_get(&loader, "alice", false, false).await.unwrap();
    policies.sort();
    assert_eq!(policies, vec!["readonly", "readwrite"], "duplicates between user and group collapse");
}

#[tokio::test]
async fn a_user_in_a_disabled_group_gets_nothing() {
    let loader = FakeLoader { sys: SRV_USERS_SYS_TYPE.to_string(), ..Default::default() };
    let mut c = with_index();
    let mut u = user("alice");
    u.credentials.groups = vec!["off".to_string()];
    c.iam_users_map.insert("alice".to_string(), u);
    let mut g = group(&["alice"]);
    g.status = STATUS_DISABLED.to_string();
    c.iam_groups_map.insert("off".to_string(), g);
    c.iam_user_policy_map.insert("alice".to_string(), new_mapped_policy("readwrite"));
    let (policies, _) = c.policy_db_get(&loader, "alice", false, false).await.unwrap();
    assert!(policies.is_empty());
}

#[tokio::test]
async fn ldap_users_resolve_through_the_sts_mapping_only() {
    let mut loader = FakeLoader { sys: LDAP_USERS_SYS_TYPE.to_string(), ..Default::default() };
    loader.sts_policies.insert("uid=bob".to_string(), new_mapped_policy("consoleAdmin"));
    let c = with_index();
    let (policies, updated) = c.policy_db_get(&loader, "uid=bob", false, false).await.unwrap();
    assert_eq!(policies, vec!["consoleAdmin"]);
    assert!(!updated.is_zero());
    assert_eq!(*loader.loads.lock().unwrap(), vec!["policy uid=bob group=false type=1"]);
}

#[test]
fn a_cache_without_a_revision_index_does_not_panic_on_a_lookup() {
    // Go calls mappingAllowed on a nil *iamRevisionIndex, which answers from the mapping alone; the port used to
    // unwrap the missing index and panic for any cache that was not populated through a store.
    let c = new_iam_cache();
    c.iam_user_policy_map.insert("alice".to_string(), new_mapped_policy("readonly"));
    let (mp, ok) = c.cached_mapped_policy("alice", REG_USER, false);
    assert!(ok);
    assert_eq!(mp.to_slice(), vec!["readonly"]);

    let mut deleted = new_mapped_policy("readonly");
    deleted.deleted = true;
    c.iam_user_policy_map.insert("bob".to_string(), deleted);
    let (mp, ok) = c.cached_mapped_policy("bob", REG_USER, false);
    assert!(!ok && mp.to_slice().is_empty(), "a deleted mapping never applies");
    assert!(!c.cached_mapped_policy("absent", REG_USER, false).1);
}

#[test]
fn the_revision_index_vetoes_a_deleted_mapping_record() {
    let c = with_index();
    c.iam_group_policy_map.insert("devs".to_string(), new_mapped_policy("readwrite"));
    assert!(c.cached_mapped_policy("devs", REG_USER, true).1, "an empty index revokes nothing");
    // the persisted tombstone of the mapping record outlives the cached entry
    let path = get_mapped_policy_path("devs", REG_USER, true);
    c.revisions.as_ref().unwrap().observe(&path, br#"{"deleted":true}"#);
    let (mp, ok) = c.cached_mapped_policy("devs", REG_USER, true);
    assert!(!ok && mp.to_slice().is_empty());
    // the same mapping name as a user is a different record and stays valid
    c.iam_user_policy_map.insert("devs".to_string(), new_mapped_policy("readonly"));
    assert!(c.cached_mapped_policy("devs", REG_USER, false).1);
}

// ----------------------------------------------------------------------------------------------------------------
// a session of a disabled parent user

pub(crate) fn session_of(parent: &str) -> UserIdentity {
    let mut u = user("sts-key");
    u.credentials.parent_user = parent.to_string();
    u.credentials.session_token = "tok".to_string();
    u.credentials.expiration = Timestamp::now() + std::time::Duration::from_hours(1);
    u
}

#[test]
fn a_session_of_a_disabled_parent_is_dead_until_the_parent_is_enabled_again() {
    let mut c = new_iam_cache();
    let mut parent = user("stsu");
    c.iam_users_map.insert("stsu".to_string(), parent.clone());
    let session = session_of("stsu");
    assert!(!c.parent_disabled(&session.credentials));

    parent.credentials.status = s3lite_auth::auth::ACCOUNT_OFF.to_string();
    c.iam_users_map.insert("stsu".to_string(), parent.clone());
    assert!(c.parent_disabled(&session.credentials));

    parent.credentials.status = s3lite_auth::auth::ACCOUNT_ON.to_string();
    c.iam_users_map.insert("stsu".to_string(), parent);
    assert!(!c.parent_disabled(&session.credentials));
}

#[test]
fn only_a_session_of_a_known_internal_user_can_have_a_disabled_parent() {
    let mut c = new_iam_cache();
    let mut off = user("stsu");
    off.credentials.status = s3lite_auth::auth::ACCOUNT_OFF.to_string();
    c.iam_users_map.insert("stsu".to_string(), off);
    assert!(!c.parent_disabled(&session_of("ldap-user").credentials), "a parent that is not an internal user");
    let mut not_a_session = session_of("stsu");
    not_a_session.credentials.session_token.clear();
    assert!(!c.parent_disabled(&not_a_session.credentials), "an access key of the user is judged by its own status");
}
