use anyhow::Result;
use crate::SiteReplicationSys;
use crate::SrBucketStatsSummary;
use crate::SrStatusInfo;
use std::collections::HashMap;
use std::sync::Arc;
use s3lite_admin_types as admin_types;
use s3lite_admin_types::gomap::GoMap;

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

#[derive(Clone, Debug, Default)]
pub struct SrUserInfo {
    pub user_info: admin_types::UserInfo,
    pub deployment_id: String,
}
impl std::ops::Deref for SrUserInfo {
    type Target = admin_types::UserInfo;
    fn deref(&self) -> &Self::Target {
        &self.user_info
    }
}

#[derive(Clone, Debug, Default)]
pub struct SrGroupDesc {
    pub group_desc: admin_types::GroupDesc,
    pub deployment_id: String,
}
impl std::ops::Deref for SrGroupDesc {
    type Target = admin_types::GroupDesc;
    fn deref(&self) -> &Self::Target {
        &self.group_desc
    }
}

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

impl SiteReplicationSys {
    /// SiteReplicationStatus returns the site replication status across clusters participating in site replication.
    pub async fn site_replication_status(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, options: admin_types::SRStatusOptions) -> Result<admin_types::SRStatusInfo> {
        let sinfo = self.compute_site_replication_status(replication, obj_api, options.clone()).await?;
        let mut info = admin_types::SRStatusInfo {
            enabled: sinfo.enabled,
            max_buckets: sinfo.max_buckets,
            max_users: sinfo.max_users,
            max_groups: sinfo.max_groups,
            max_policies: sinfo.max_policies,
            max_ilm_expiry_rules: sinfo.max_ilm_expiry_rules,
            // siteReplicationStatus leaves both maps nil until site replication is enabled
            sites: if sinfo.enabled { sinfo.sites.clone().into() } else { GoMap::nil() },
            stats_summary: if sinfo.enabled { sinfo.stats_summary.clone().into() } else { GoMap::nil() },
            metrics: sinfo.metrics.clone(),
            ..Default::default()
        };
        collect_status_stats(&mut info, &sinfo, &options);
        Ok(info)
    }
}

/// Copies the per site stats of the entities with a mismatch (all of them for the requested entity kind) into `target`.
fn collect_stats<Stat, Summary>(
    target: &mut GoMap<String, HashMap<String, Summary>>,
    source: &HashMap<String, HashMap<String, Stat>>,
    num_sites: usize,
    wanted: impl Fn(&Stat) -> bool,
    summary_of: impl Fn(&Stat) -> Summary,
) {
    *target = GoMap::make();
    for (name, per_site) in source.iter() {
        for (deployment_id, stat) in per_site.iter().filter(|(_, stat)| wanted(stat)) {
            target.entry(name.clone()).or_insert_with(|| HashMap::with_capacity(num_sites)).insert(deployment_id.clone(), summary_of(stat));
        }
    }
}

fn collect_status_stats(info: &mut admin_types::SRStatusInfo, sinfo: &SrStatusInfo, options: &admin_types::SRStatusOptions) {
    let num_sites = info.sites.len();
    collect_stats(&mut info.bucket_stats, &sinfo.bucket_stats, num_sites, |state| bucket_stat_needs_report(state) || options.entity == admin_types::SR_BUCKET_ENTITY, |state| state.sr_bucket_stats_summary.clone());
    collect_stats(&mut info.user_stats, &sinfo.user_stats, num_sites, |state| state.policy_mismatch || state.user_info_mismatch || options.entity == admin_types::SR_USER_ENTITY, |state| state.sr_user_stats_summary.clone());
    collect_stats(&mut info.group_stats, &sinfo.group_stats, num_sites, |state| state.policy_mismatch || state.group_desc_mismatch || options.entity == admin_types::SR_GROUP_ENTITY, |state| state.sr_group_stats_summary.clone());
    collect_stats(&mut info.policy_stats, &sinfo.policy_stats, num_sites, |state| state.policy_mismatch || options.entity == admin_types::SR_POLICY_ENTITY, |state| state.sr_policy_stats_summary.clone());
    collect_stats(&mut info.ilm_expiry_stats, &sinfo.ilm_expiry_rules_stats, num_sites, |state| state.ilm_expiry_rule_mismatch || options.entity == admin_types::SRILM_EXPIRY_RULE_ENTITY, |state| state.srilm_expiry_stats_summary.clone());
}

/// Whether a configuration of the bucket differs between the sites.
fn bucket_stat_needs_report(state: &SrBucketStatsSummary) -> bool {
    state.tag_mismatch
        || state.versioning_config_mismatch
        || state.o_lock_config_mismatch
        || state.sse_config_mismatch
        || state.cors_cfg_mismatch
        || state.policy_mismatch
        || state.replication_cfg_mismatch
        || state.quota_cfg_mismatch
}

pub const REPLICATION_STATUS_FIELD: &str = "ReplicationStatus";
