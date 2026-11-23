use crate::admin_types;
use crate::site_replication::sr_policy_mapping::SrPolicyMapping;
use crate::site_replication::sr_user_info::SrUserInfo;

#[derive(Clone, Debug, Default)]
pub struct SrUserStatsSummary {
    pub sr_user_stats_summary: admin_types::SRUserStatsSummary,
    pub user_info: SrUserInfo,
    pub user_policy: SrPolicyMapping,
}

impl std::ops::Deref for SrUserStatsSummary {
    type Target = admin_types::SRUserStatsSummary;
    fn deref(&self) -> &Self::Target {
        &self.sr_user_stats_summary
    }
}

impl std::ops::DerefMut for SrUserStatsSummary {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.sr_user_stats_summary
    }
}
