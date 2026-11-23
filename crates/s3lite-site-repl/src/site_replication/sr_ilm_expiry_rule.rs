use crate::admin_types;

#[derive(Clone, Debug, Default)]
pub struct SrILMExpiryRule {
    pub ilm_expiry_rule: admin_types::ILMExpiryRule,
    pub deployment_id: String,
}

impl std::ops::Deref for SrILMExpiryRule {
    type Target = admin_types::ILMExpiryRule;
    fn deref(&self) -> &Self::Target {
        &self.ilm_expiry_rule
    }
}
