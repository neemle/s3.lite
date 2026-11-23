use crate::admin_types;

#[derive(Clone, Debug, Default)]
pub struct SrPolicyMapping {
    pub sr_policy_mapping: admin_types::SRPolicyMapping,
    pub deployment_id: String,
}

impl std::ops::Deref for SrPolicyMapping {
    type Target = admin_types::SRPolicyMapping;
    fn deref(&self) -> &Self::Target {
        &self.sr_policy_mapping
    }
}
