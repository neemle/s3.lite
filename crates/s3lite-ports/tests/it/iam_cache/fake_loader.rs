use s3lite_time::Timestamp;
use s3lite_auth::jwt::MapClaims;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::iam_cache::{IamCache, IamMappingLoader, new_iam_cache};
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_types::domain::types::IamError;
use s3lite_types::reloc::iam::{
    GroupInfo, LDAP_USERS_SYS_TYPE, MappedPolicy, MappedPolicyMap, REG_USER, SRV_USERS_SYS_TYPE,
    STATUS_DISABLED, STATUS_ENABLED, STS_USER, UserIdentity, get_mapped_policy_path,
    new_mapped_policy,
};
use std::collections::HashMap;
use std::sync::Mutex;
use crate::iam_cache::group_user::group;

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
            Some(value) => {
                map.insert(group.to_string(), value.clone());
                Ok(())
            }
            None if self.lenient_groups => Ok(()),
            None => Err(anyhow::Error::new(IamError::NoSuchGroup)),
        }
    }
    async fn load_mapped_policy(&self, _: &Ctx, key: MappedPolicyKey<'_>, mapped_policy_map: &MappedPolicyMap) -> anyhow::Result<()> {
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
                mapped_policy_map.insert(name.to_string(), mp.clone());
                Ok(())
            }
            None => Err(anyhow::Error::new(IamError::NoSuchPolicy)),
        }
    }
}
