use crate::admin_types;

#[derive(Clone, Debug, Default)]
pub struct SrILMExpiryRuleStatsSummary {
    pub srilm_expiry_stats_summary: admin_types::SRILMExpiryStatsSummary,
}

impl std::ops::Deref for SrILMExpiryRuleStatsSummary {
    type Target = admin_types::SRILMExpiryStatsSummary;
    fn deref(&self) -> &Self::Target {
        &self.srilm_expiry_stats_summary
    }
}

impl std::ops::DerefMut for SrILMExpiryRuleStatsSummary {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.srilm_expiry_stats_summary
    }
}
