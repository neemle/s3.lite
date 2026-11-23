use crate::prelude::Result;
use base64::Engine;
use crate::{
    BucketInfo, BucketMetadata, SrState, admin_types, canonical_bucket_policy,
    get_bucket_quota_size, time_is_zero,
};
use anyhow::anyhow;
use crate::internal::bucket::replication as sreplication;
use std::collections::HashMap;
use crate::s3_client::pkg::set;
use crate::pkg::policy;
use crate::admin_types::gomap::GoMap;
use crate::internal::bucket::lifecycle;
use crate::site_replication::err_sr::err_sr_backend_issue;
use crate::site_replication::equal_site::{is_group_desc_equal, is_user_info_equal};
use crate::site_replication::site_cells::SiteCells;
use crate::site_replication::sr_bucket_stats_summary::SrBucketStatsSummary;

/// Whether a configuration of the bucket differs between the sites.
pub(super) fn bucket_stat_needs_report(state: &SrBucketStatsSummary) -> bool {
    state.tag_mismatch
        || state.versioning_config_mismatch
        || state.o_lock_config_mismatch
        || state.sse_config_mismatch
        || state.cors_cfg_mismatch
        || state.policy_mismatch
        || state.replication_cfg_mismatch
        || state.quota_cfg_mismatch
}

/// Fills `table` with one cell per site for every entity name that any site reports. `entities` selects the entity map of a
/// site report; `make_cell` builds a cell from the entity name, the entity of that site (`None` when the site lacks it) and the
/// deployment id of the site.
pub(super) fn collect_site_cells<Entity, Cell: Clone + Default>(
    table: &mut SiteCells<Cell>,
    reports: &[admin_types::SRInfo],
    entities: impl Fn(&admin_types::SRInfo) -> &GoMap<String, Entity>,
    make_cell: impl Fn(&str, Option<&Entity>, &str) -> Cell,
) {
    let names: std::collections::HashSet<&String> = reports.iter().flat_map(|report| entities(report).keys()).collect();
    for (site_index, report) in reports.iter().enumerate() {
        for name in names.iter() {
            let cell = make_cell(name, entities(report).get(*name), &report.deployment_id);
            table.entry((*name).clone()).or_insert_with(|| vec![Cell::default(); reports.len()])[site_index] = cell;
        }
    }
}

/// isReplicated returns true if count of replicated matches the number of
/// sites and there is atmost one unique entry in the set.
pub fn is_replicated(cnt_replicated: i32, total: i32, val_set: &set::StringSet) -> bool {
    if cnt_replicated > 0 && cnt_replicated < total {
        return false;
    }
    // more than one entry: one or more sites has differing tags/policy
    val_set.len() <= 1
}

/// Whether every item equals the first one, by `same`.
fn all_match_first<Item>(items: &[Item], same: impl Fn(&Item, &Item) -> bool) -> bool {
    items.first().is_none_or(|first| items.iter().skip(1).all(|item| same(first, item)))
}

/// isIAMPolicyReplicated returns true if count of replicated IAM policies matches total
/// number of sites and IAM policies are identical.
pub fn is_iam_policy_replicated(cnt_replicated: i32, total: i32, policies: &[policy::Policy]) -> bool {
    if cnt_replicated > 0 && cnt_replicated != total {
        return false;
    }
    // check if policies match between sites
    all_match_first(policies, |first, policy| first == policy)
}

/// isPolicyMappingReplicated returns true if count of replicated IAM policy mappings matches total
/// number of sites and IAM policy mappings are identical.
pub fn is_policy_mapping_replicated(cnt_replicated: i32, total: i32, policies: &[admin_types::SRPolicyMapping]) -> bool {
    if cnt_replicated > 0 && cnt_replicated != total {
        return false;
    }
    // check if policies match between sites
    all_match_first(policies, |first, mapping| first.is_group == mapping.is_group && first.policy == mapping.policy && first.user_or_group == mapping.user_or_group)
}

pub fn is_user_info_replicated(cnt_replicated: i32, total: i32, uis: &[admin_types::UserInfo]) -> bool {
    if cnt_replicated > 0 && cnt_replicated != total {
        return false;
    }
    // check if policies match between sites
    all_match_first(uis, is_user_info_equal)
}

pub fn is_group_desc_replicated(cnt_replicated: i32, total: i32, gds: &[admin_types::GroupDesc]) -> bool {
    if cnt_replicated > 0 && cnt_replicated != total {
        return false;
    }
    // check if policies match between sites
    all_match_first(gds, is_group_desc_equal)
}

/// Whether two bucket quotas are the same limit.
fn quotas_match(reference: &admin_types::BucketQuota, quota: &admin_types::BucketQuota) -> bool {
    if reference.type_ != quota.type_ {
        return false;
    }
    if reference.type_ == admin_types::HARD_QUOTA {
        return get_bucket_quota_size(Some(reference)) == get_bucket_quota_size(Some(quota));
    }
    reference.size == quota.size && reference.quota == quota.quota
}

pub fn is_bkt_quota_cfg_replicated(total: i32, quota_cfgs: &[Option<admin_types::BucketQuota>]) -> bool {
    let configured = quota_cfgs.iter().flatten().count() as i32;
    if configured == 0 {
        return true;
    }
    if configured != total {
        return false;
    }
    let Some(reference) = quota_cfgs.first().and_then(Option::as_ref) else { return false };
    quota_cfgs.iter().skip(1).all(|quota| quota.as_ref().is_some_and(|quota| quotas_match(reference, quota)))
}

/// isBktPolicyReplicated returns true if count of replicated bucket policies matches total
/// number of sites and bucket policies are identical.
pub fn is_bkt_policy_replicated(total: i32, policies: &[Option<policy::BucketPolicy>]) -> bool {
    let configured = policies.iter().flatten().count() as i32;
    if configured > 0 && configured != total {
        return false;
    }
    // check if policies match between sites
    let mut keys = Vec::with_capacity(policies.len());
    for bucket_policy in policies.iter().flatten() {
        // Heal treats statement/set permutations as the same effective state.
        // Status must agree even when an upgraded peer retains legacy bytes.
        let Ok(key) = canonical_bucket_policy(bucket_policy) else { return false };
        keys.push(key);
    }
    all_match_first(&keys, |first, key| first == key)
}

/// Whether a replication rule of a bucket is a site replication rule with all replication features enabled.
fn is_site_replication_rule(rule: &sreplication::Rule) -> bool {
    rule.id.starts_with("site-repl-")
        && rule.delete_marker_replication.status != sreplication::DISABLED
        && rule.delete_replication.status != sreplication::DISABLED
        && rule.existing_object_replication.status != sreplication::DISABLED
        && rule.source_selection_criteria.replica_modifications.status != sreplication::DISABLED
}

/// isBktReplCfgReplicated returns true if all the sites have same number
/// of replication rules with all replication features enabled.
pub fn is_bkt_repl_cfg_replicated(total: i32, cfgs: &[Option<sreplication::Config>]) -> bool {
    let configured = cfgs.iter().flatten().count() as i32;
    if configured > 0 && configured != total {
        return false;
    }
    // check if policies match between sites
    let Some(reference) = cfgs.first().and_then(Option::as_ref) else {
        return configured == 0;
    };
    cfgs.iter().skip(1).flatten().all(|config| {
        reference.rules.len() == config.rules.len() && config.rules.len() as i32 == total - 1 && config.rules.iter().all(is_site_replication_rule)
    })
}

/// isILMExpRuleReplicated returns true if count of replicated ILM Expiry rules matches total
/// number of sites and ILM expiry rules are identical.
pub fn is_ilm_exp_rule_replicated(cnt_replicated: i32, total: i32, rules: &[lifecycle::Rule]) -> bool {
    if cnt_replicated > 0 && cnt_replicated != total {
        return false;
    }
    // check if policies match between sites
    let Some((first, others)) = rules.split_first() else { return true };
    if others.is_empty() {
        return true;
    }
    let marshaled = |rule: &lifecycle::Rule| lifecycle::xml_marshal(rule, "Rule");
    let Ok(first_data) = marshaled(first) else { return false };
    // Check equality of rules
    others.iter().all(|rule| marshaled(rule).is_ok_and(|data| data == first_data))
}

/// Whether a bucket is live: it was never deleted, or it was created again after its deletion.
pub(super) fn bucket_is_live(bucket_info: &BucketInfo) -> bool {
    time_is_zero(&bucket_info.deleted) || (!time_is_zero(&bucket_info.created) && bucket_info.created > bucket_info.deleted)
}

/// The base64 form of a stored bucket configuration document, `None` when the bucket has no such configuration.
pub(super) fn encoded_config(document: &[u8]) -> Option<String> {
    (!document.is_empty()).then(|| base64::engine::general_purpose::STANDARD.encode(document))
}

/// The rules of the lifecycle configuration that expire objects.
fn expiry_rules(lifecycle_config: &lifecycle::Lifecycle) -> impl Iterator<Item = &lifecycle::Rule> {
    lifecycle_config.rules.iter().filter(|rule| !rule.expiration.is_null() || !rule.noncurrent_version_expiration.is_null())
}

/// The lifecycle configuration with the expiry rules of `lifecycle_config` only (without their transition details).
pub fn expiry_only_lifecycle(lifecycle_config: &lifecycle::Lifecycle) -> lifecycle::Lifecycle {
    let mut expiry_config = lifecycle::Lifecycle::default();
    expiry_config.xml_name = lifecycle_config.xml_name.clone();
    // copy the non transition details of the rule
    expiry_config.rules = expiry_rules(lifecycle_config).map(|rule| rule.clone_non_transition()).collect();
    expiry_config
}

/// The expiry rule a site reported: the XML of one `Rule` as the lifecycle marshals it.
pub fn parse_expiry_rule(rule_xml: &str) -> Result<lifecycle::Rule> {
    let document = format!("<LifecycleConfiguration>{rule_xml}</LifecycleConfiguration>");
    lifecycle::Lifecycle::unmarshal_xml_bytes(document.as_bytes())?.rules.into_iter().next().ok_or_else(|| anyhow!("no rule in the expiry rule document"))
}

/// Reports the expiry rules of the bucket lifecycle (the rules without transitions) as one lifecycle document.
pub(super) fn fill_expiry_lifecycle(report: &mut admin_types::SRBucketInfo, metadata: &BucketMetadata) -> Result<()> {
    let Some(lifecycle_config) = &metadata.lifecycle_config else {
        return Ok(());
    };
    let mut expiry_config = expiry_only_lifecycle(lifecycle_config);
    expiry_config.expiry_updated_at = lifecycle_config.expiry_updated_at;
    let config_data = expiry_config.marshal_xml_bytes().map_err(err_sr_backend_issue)?;
    report.expiry_lc_config = Some(base64::engine::general_purpose::STANDARD.encode(&config_data));
    // if all non expiry rules only, ExpiryUpdatedAt would be nil
    if let Some(updated_at) = lifecycle_config.expiry_updated_at {
        report.expiry_lc_config_updated_at = updated_at;
    }
    Ok(())
}

/// Adds the expiry rules of one bucket lifecycle (the rules without transitions) to `all_rules`.
pub(super) fn collect_expiry_rules(all_rules: &mut HashMap<String, admin_types::ILMExpiryRule>, bucket: &str, metadata: &BucketMetadata) -> Result<()> {
    let Some(lifecycle_config) = metadata.lifecycle_config.as_ref().filter(|lifecycle_config| lifecycle_config.has_expiry()) else {
        return Ok(());
    };
    let updated_at = lifecycle_config.expiry_updated_at.unwrap_or_default();
    for rule in expiry_rules(lifecycle_config) {
        // copy the non transition details of the rule
        let rule_data = lifecycle::xml_marshal(&rule.clone_non_transition(), "Rule").map(std::string::String::into_bytes).map_err(err_sr_backend_issue)?;
        all_rules.insert(rule.id.clone(), admin_types::ILMExpiryRule { ilm_rule: String::from_utf8_lossy(&rule_data).to_string(), bucket: bucket.to_string(), updated_at });
    }
    Ok(())
}

pub(super) fn partial_edit_status(detail: String) -> admin_types::ReplicateEditStatus {
    admin_types::ReplicateEditStatus { status: admin_types::REPLICATE_ADD_STATUS_PARTIAL.to_string(), err_detail: detail, ..Default::default() }
}

/// Enables or disables the ILM expiry replication of all peers as the options ask; the status to answer with when it is
/// already in the asked state.
pub(super) fn apply_ilm_expiry_options(state: &mut SrState, options: &admin_types::SREditOptions, success_msg: &mut String) -> std::result::Result<(), admin_types::ReplicateEditStatus> {
    for (asked, enabled) in [(options.disable_ilm_expiry_replication, false), (options.enable_ilm_expiry_replication, true)] {
        if !asked {
            continue;
        }
        for peer in state.peers.values_mut() {
            if peer.replicate_ilm_expiry == enabled {
                return Err(partial_edit_status(format!("ILM expiry already set to {enabled}")));
            }
            peer.replicate_ilm_expiry = enabled;
        }
        *success_msg = format!("{success_msg}\n- replicate-ilm-expiry: {enabled}");
    }
    Ok(())
}
