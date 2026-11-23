use crate::admin_types;
use crate::site_replication::sr_policy_mapping::SrPolicyMapping;
use crate::site_replication::sr_group_desc::SrGroupDesc;

#[derive(Clone, Debug, Default)]
pub struct SrGroupStatsSummary {
    pub sr_group_stats_summary: admin_types::SRGroupStatsSummary,
    pub group_desc: SrGroupDesc,
    pub group_policy: SrPolicyMapping,
}

impl std::ops::Deref for SrGroupStatsSummary {
    type Target = admin_types::SRGroupStatsSummary;
    fn deref(&self) -> &Self::Target {
        &self.sr_group_stats_summary
    }
}

impl std::ops::DerefMut for SrGroupStatsSummary {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.sr_group_stats_summary
    }
}
