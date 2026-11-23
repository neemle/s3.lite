use crate::admin_types;
use crate::site_replication::sr_policy::SrPolicy;

#[derive(Clone, Debug, Default)]
pub struct SrPolicyStatsSummary {
    pub sr_policy_stats_summary: admin_types::SRPolicyStatsSummary,
    pub policy: SrPolicy,
}

impl std::ops::Deref for SrPolicyStatsSummary {
    type Target = admin_types::SRPolicyStatsSummary;
    fn deref(&self) -> &Self::Target {
        &self.sr_policy_stats_summary
    }
}

impl std::ops::DerefMut for SrPolicyStatsSummary {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.sr_policy_stats_summary
    }
}
