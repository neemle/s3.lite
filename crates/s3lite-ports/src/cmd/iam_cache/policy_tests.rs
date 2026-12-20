use super::group_tests::{group, user};
use super::{IamMappingLoader, new_iam_cache};
use crate::ports::iam::MappedPolicyKey;
use crate::prelude::Result;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::domain::types::typed_errors::IamError;
use s3lite_types::reloc::iam::{
    GroupInfo, IAMUserType, IamRevision, IamRevisionIndex, LDAP_USERS_SYS_TYPE, MappedPolicy, MappedPolicyMap,
    REG_USER, SRV_USERS_SYS_TYPE, STATUS_DISABLED, STATUS_ENABLED, STS_USER, UsersSysType, get_mapped_policy_path,
};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Default)]
struct PolicyStore {
    mode: UsersSysType,
    groups: HashMap<String, GroupInfo>,
    mappings: HashMap<(String, IAMUserType, bool), MappedPolicy>,
    reads: parking_lot::Mutex<Vec<String>>,
    offline: bool,
    unreadable: Option<(String, IAMUserType, bool)>,
}

impl PolicyStore {
    fn internal() -> Self {
        Self { mode: SRV_USERS_SYS_TYPE.into(), ..Default::default() }
    }

    fn map(&mut self, name: &str, user_type: IAMUserType, is_group: bool, policy: &str) {
        let mapping = MappedPolicy { policies: policy.into(), ..Default::default() };
        self.mappings.insert((name.into(), user_type, is_group), mapping);
    }
}

#[async_trait::async_trait]
impl IamMappingLoader for PolicyStore {
    fn get_users_sys_type(&self) -> UsersSysType {
        self.mode.clone()
    }

    async fn load_group(&self, _ctx: &Ctx, name: &str, map: &mut HashMap<String, GroupInfo>) -> Result<()> {
        anyhow::ensure!(!self.offline, "identity store is offline");
        if let Some(group) = self.groups.get(name) {
            map.insert(name.into(), group.clone());
        }
        Ok(())
    }

    async fn load_mapped_policy(&self, _ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap) -> Result<()> {
        self.reads.lock().push(key.name.into());
        anyhow::ensure!(!self.offline, "policy store is offline");
        let key_tuple = (key.name.to_owned(), key.user_type, key.is_group);
        anyhow::ensure!(self.unreadable.as_ref() != Some(&key_tuple), "cannot decode policy mapping");
        let policy = self.mappings.get(&key_tuple).ok_or_else(|| anyhow::Error::new(IamError::NoSuchPolicy))?;
        mapping.insert(key.name.into(), policy.clone());
        Ok(())
    }
}

#[tokio::test]
async fn the_fallback_loads_the_mapping_of_every_group_and_the_cached_pass_skips_a_disabled_one() {
    let mut store = PolicyStore::internal();
    store.map("archived-staff", REG_USER, true, "inventory-read");
    store.map("unregistered", REG_USER, true, "ledger-read");
    let mut cache = new_iam_cache();
    cache
        .iam_groups_map
        .insert("archived-staff".into(), GroupInfo { status: STATUS_DISABLED.into(), ..Default::default() });
    let mut names = vec!["archived-staff".to_string(), "unregistered".to_string()];
    assert_eq!(cache.policy_db_get_groups(&store, false, &names).await.unwrap(), ["inventory-read", "ledger-read"]);
    assert_eq!(*store.reads.lock(), ["archived-staff", "unregistered"]);

    // a cached mapping of an enabled group answers first: the others add nothing and nothing is read
    cache.iam_groups_map.insert("current".into(), group(&[]));
    cache.iam_group_policy_map.insert("current".into(), MappedPolicy { policies: "current-read".into(), ..Default::default() });
    names.push("current".into());
    assert_eq!(cache.policy_db_get_groups(&store, false, &names).await.unwrap(), ["current-read"]);
    assert_eq!(*store.reads.lock(), ["archived-staff", "unregistered"]);
}

#[tokio::test]
async fn an_external_group_can_load_a_mapping_and_missing_mappings_contribute_nothing() {
    let mut store = PolicyStore { mode: LDAP_USERS_SYS_TYPE.into(), ..Default::default() };
    store.map("cn=archivists", REG_USER, true, "archive-read");
    let cache = new_iam_cache();
    let groups = ["cn=archivists".into(), "cn=unmapped".into()];
    assert!(cache.policy_db_get_groups(&store, true, &groups).await.unwrap().is_empty());
    assert!(store.reads.lock().is_empty());
    assert_eq!(cache.policy_db_get_groups(&store, false, &groups).await.unwrap(), ["archive-read"]);
    assert_eq!(*store.reads.lock(), ["cn=archivists", "cn=unmapped"]);

    store.offline = true;
    assert_eq!(cache.policy_db_get_groups(&store, false, &groups).await.unwrap(), ["archive-read"]);
    let error = cache.policy_db_get_groups(&store, false, &["cn=not-in-cache".into()]).await.unwrap_err();
    assert!(error.to_string().contains("policy store is offline"));
}

#[tokio::test]
async fn a_direct_group_lookup_respects_stored_group_status_and_the_supplied_policy_flag() {
    let mut store = PolicyStore::internal();
    store.groups.insert("reviewers".into(), group(&[]));
    store.map("reviewers", REG_USER, true, "review-metadata");
    let mut cache = new_iam_cache();
    let error = cache.policy_db_get(&store, "unregistered", true, false).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchGroup));
    assert!(cache.policy_db_get(&store, "reviewers", true, true).await.unwrap().0.is_empty());
    assert!(store.reads.lock().is_empty());
    assert_eq!(cache.policy_db_get(&store, "reviewers", true, false).await.unwrap().0, ["review-metadata"]);

    let mut disabled = group(&[]);
    disabled.status = STATUS_DISABLED.into();
    cache.iam_groups_map.insert("reviewers".into(), disabled);
    assert!(cache.policy_db_get(&store, "reviewers", true, false).await.unwrap().0.is_empty());
    cache.iam_groups_map.get_mut("reviewers").unwrap().status = STATUS_ENABLED.into();
    assert_eq!(cache.policy_db_get(&store, "reviewers", true, true).await.unwrap().0, ["review-metadata"]);
}

#[tokio::test]
async fn a_users_direct_and_group_mappings_combine_and_disabled_groups_are_denied() {
    let mut store = PolicyStore::internal();
    store.map("marin", REG_USER, false, "list");
    store.map("records", REG_USER, true, "archive-read,list");
    store.map("contributor", REG_USER, true, "archive-write");
    let mut cache = new_iam_cache();
    let mut identity = user("marin");
    identity.credentials.groups.push("records".into());
    cache.iam_users_map.insert("marin".into(), identity);
    cache.iam_groups_map.insert("records".into(), group(&[]));
    cache.iam_groups_map.insert("contributor".into(), group(&["marin"]));
    cache.build_user_group_memberships();
    let mut policies = cache.policy_db_get(&store, "marin", false, false).await.unwrap().0;
    policies.sort();
    assert_eq!(policies, ["archive-read", "archive-write", "list"]);

    cache.iam_groups_map.get_mut("contributor").unwrap().status = STATUS_DISABLED.into();
    assert!(cache.policy_db_get(&store, "marin", false, false).await.unwrap().0.is_empty());
    cache.iam_groups_map.get_mut("records").unwrap().status = STATUS_DISABLED.into();
    assert!(cache.policy_db_get(&store, "marin", false, false).await.unwrap().0.is_empty());
    cache.iam_users_map.get_mut("marin").unwrap().credentials.status = s3lite_auth::auth::ACCOUNT_OFF.into();
    assert!(cache.policy_db_get(&store, "marin", false, false).await.unwrap().0.is_empty());
}

#[tokio::test]
async fn an_internal_session_parent_can_use_its_separate_sts_mapping() {
    let mut store = PolicyStore::internal();
    store.map("parent", STS_USER, false, "session-data");
    let cache = new_iam_cache();
    assert_eq!(cache.policy_db_get(&store, "parent", false, false).await.unwrap().0, ["session-data"]);
    assert!(cache.policy_db_get(&store, "unmapped", false, false).await.unwrap().0.is_empty());
    assert_eq!(*store.reads.lock(), ["parent", "parent", "unmapped", "unmapped"]);
}

#[tokio::test]
async fn a_persisted_tombstone_takes_precedence_over_a_cached_external_mapping() {
    let name = "cn=external-user";
    let mut store = PolicyStore { mode: LDAP_USERS_SYS_TYPE.into(), ..Default::default() };
    store.map(name, STS_USER, false, "external-read");
    let mut cache = new_iam_cache();
    let index = Arc::new(IamRevisionIndex::default());
    cache.revisions = Some(index.clone());
    assert_eq!(cache.policy_db_get(&store, name, false, false).await.unwrap().0, ["external-read"]);
    let record = IamRevision {
        updated_at: Timestamp::from_unix(1_720_000_100, 0).unwrap(),
        deleted: true,
        ..Default::default()
    };
    let path = get_mapped_policy_path(name, STS_USER, false);
    index.observe(&path, &serde_json::to_vec(&record).unwrap());
    assert!(cache.policy_db_get(&store, name, false, false).await.unwrap().0.is_empty());
}

#[tokio::test]
async fn a_store_failure_is_returned_by_uncached_user_and_group_lookups() {
    let mut store = PolicyStore { offline: true, ..PolicyStore::internal() };
    let cache = new_iam_cache();
    let error = cache.policy_db_get(&store, "unloaded", true, false).await.unwrap_err();
    assert_eq!(error.to_string(), "identity store is offline");
    let error = cache.policy_db_get(&store, "unloaded", false, false).await.unwrap_err();
    assert_eq!(error.to_string(), "policy store is offline");
    store.mode = LDAP_USERS_SYS_TYPE.into();
    let error = cache.policy_db_get(&store, "cn=unloaded", false, false).await.unwrap_err();
    assert_eq!(error.to_string(), "policy store is offline");
}

#[tokio::test]
async fn external_policy_resolution_can_use_a_group_mapping_already_present_in_the_cache() {
    let store = PolicyStore { mode: LDAP_USERS_SYS_TYPE.into(), ..Default::default() };
    let user = "uid=archive-operator";
    let group_name = "cn=storage-operators";
    let mut cache = new_iam_cache();
    cache.iam_groups_map.insert(group_name.into(), group(&[user]));
    cache.build_user_group_memberships();
    let policy = MappedPolicy { policies: "archive-list".into(), ..Default::default() };
    cache.iam_group_policy_map.insert(group_name.into(), policy);
    assert_eq!(cache.policy_db_get(&store, user, false, false).await.unwrap().0, ["archive-list"]);
    assert_eq!(cache.policy_db_get(&store, group_name, true, false).await.unwrap().0, ["archive-list"]);
}

#[tokio::test]
async fn a_damaged_group_mapping_is_reported_for_direct_and_user_membership_lookups() {
    let group_name = "publishers";
    let mut store = PolicyStore::internal();
    store.unreadable = Some((group_name.into(), REG_USER, true));
    let mut cache = new_iam_cache();
    cache.iam_groups_map.insert(group_name.into(), group(&["marin"]));
    cache.build_user_group_memberships();
    let direct = cache.policy_db_get(&store, group_name, true, false).await.unwrap_err();
    assert_eq!(direct.to_string(), "cannot decode policy mapping");
    let membership = cache.policy_db_get(&store, "marin", false, false).await.unwrap_err();
    assert_eq!(membership.to_string(), "cannot decode policy mapping");
    let mut embedded = user("river");
    embedded.credentials.groups.push(group_name.into());
    cache.iam_users_map.insert("river".into(), embedded);
    let membership = cache.policy_db_get(&store, "river", false, false).await.unwrap_err();
    assert_eq!(membership.to_string(), "cannot decode policy mapping");
}

#[tokio::test]
async fn an_unreadable_sts_mapping_is_not_treated_like_an_unmapped_parent() {
    let mut store = PolicyStore::internal();
    store.unreadable = Some(("parent".into(), STS_USER, false));
    let cache = new_iam_cache();
    let error = cache.policy_db_get(&store, "parent", false, false).await.unwrap_err();
    assert_eq!(error.to_string(), "cannot decode policy mapping");
    assert_eq!(*store.reads.lock(), ["parent", "parent"]);
}
