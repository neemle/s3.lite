use crate::admin_types;
use crate::site_replication::replicated_expiry::collect_site_cells;
use crate::site_replication::sr_bucket_meta_info::SrBucketMetaInfo;
use crate::site_replication::sr_policy::SrPolicy;
use crate::site_replication::sr_policy_mapping::SrPolicyMapping;
use crate::site_replication::sr_user_info::SrUserInfo;
use crate::site_replication::sr_group_desc::SrGroupDesc;
use crate::site_replication::sr_ilm_expiry_rule::SrILMExpiryRule;
use crate::site_replication::site_cells::SiteCells;

/// The per site cells of every entity kind of a status request.
#[derive(Default)]
pub(super) struct SiteCellTables {
    pub(super) buckets: SiteCells<SrBucketMetaInfo>,
    pub(super) policies: SiteCells<SrPolicy>,
    pub(super) user_policies: SiteCells<SrPolicyMapping>,
    pub(super) group_policies: SiteCells<SrPolicyMapping>,
    pub(super) user_infos: SiteCells<SrUserInfo>,
    pub(super) group_descriptions: SiteCells<SrGroupDesc>,
    pub(super) ilm_expiry_rules: SiteCells<SrILMExpiryRule>,
}

impl SiteCellTables {
pub(super) fn collect(reports: &[admin_types::SRInfo]) -> Self {
        let mut tables = Self::default();
        collect_site_cells(&mut tables.buckets, reports, |report| &report.buckets, |name, bucket_info, deployment_id| SrBucketMetaInfo {
            sr_bucket_info: bucket_info.cloned().unwrap_or_else(|| admin_types::SRBucketInfo { bucket: name.to_string(), ..Default::default() }),
            deployment_id: deployment_id.to_string(),
        });
        // if an entity is not present in a site, the zero value is used for it.
        collect_site_cells(&mut tables.policies, reports, |report| &report.policies, |_, policy, deployment_id| SrPolicy {
            sriam_policy: policy.cloned().unwrap_or_default(),
            deployment_id: deployment_id.to_string(),
        });
        collect_site_cells(&mut tables.user_policies, reports, |report| &report.user_policies, |_, mapping, deployment_id| SrPolicyMapping {
            sr_policy_mapping: mapping.cloned().unwrap_or_default(),
            deployment_id: deployment_id.to_string(),
        });
        collect_site_cells(&mut tables.group_policies, reports, |report| &report.group_policies, |_, mapping, deployment_id| SrPolicyMapping {
            sr_policy_mapping: mapping.cloned().unwrap_or_default(),
            deployment_id: deployment_id.to_string(),
        });
        collect_site_cells(&mut tables.user_infos, reports, |report| &report.user_info_map, |_, user_info, deployment_id| SrUserInfo {
            user_info: user_info.cloned().unwrap_or_default(),
            deployment_id: deployment_id.to_string(),
        });
        collect_site_cells(&mut tables.group_descriptions, reports, |report| &report.group_desc_map, |_, description, deployment_id| SrGroupDesc {
            group_desc: description.cloned().unwrap_or_default(),
            deployment_id: deployment_id.to_string(),
        });
        collect_site_cells(&mut tables.ilm_expiry_rules, reports, |report| &report.ilm_expiry_rules, |_, rule, deployment_id| SrILMExpiryRule {
            ilm_expiry_rule: rule.cloned().unwrap_or_default(),
            deployment_id: deployment_id.to_string(),
        });
        tables
    }
}
