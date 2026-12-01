use super::{IamMappingLoader, new_iam_cache};
use crate::ports::iam::MappedPolicyKey;
use crate::prelude::Result;
use s3lite_ctx::Ctx;
use s3lite_types::domain::types::typed_errors::IamError;
use s3lite_types::reloc::iam::{
    GroupInfo, IAMUserType, MappedPolicy, MappedPolicyMap, REG_USER, SRV_USERS_SYS_TYPE, STATUS_DISABLED,
    STATUS_ENABLED, UsersSysType,
};
use std::collections::HashMap;

#[derive(Default)]
struct PolicyStore {
    mode: UsersSysType,
    groups: HashMap<String, GroupInfo>,
    mappings: HashMap<(String, IAMUserType, bool), MappedPolicy>,
    reads: parking_lot::Mutex<Vec<String>>,
    offline: bool,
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
        let policy = self.mappings.get(&key_tuple).ok_or_else(|| anyhow::Error::new(IamError::NoSuchPolicy))?;
        mapping.insert(key.name.into(), policy.clone());
        Ok(())
    }
}

#[tokio::test]
async fn an_internal_group_cannot_contribute_policy_through_fallback_after_it_is_disabled() {
    let mut store = PolicyStore::internal();
    store.map("archived-staff", REG_USER, true, "inventory-read");
    let mut cache = new_iam_cache();
    cache.iam_groups_map.insert("archived-staff".into(), GroupInfo { status: STATUS_DISABLED.into(), ..Default::default() });
    let names = ["archived-staff".into()];
    let policies = cache.policy_db_get_groups(&store, false, &names).await.unwrap();
    assert!(policies.is_empty());
    assert!(store.reads.lock().is_empty());

    cache.iam_groups_map.get_mut("archived-staff").unwrap().status = STATUS_ENABLED.into();
    assert_eq!(cache.policy_db_get_groups(&store, false, &names).await.unwrap(), ["inventory-read"]);
    assert_eq!(*store.reads.lock(), ["archived-staff"]);
}
