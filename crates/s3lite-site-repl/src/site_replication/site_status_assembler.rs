use s3lite_types::reloc::iam::whole_built_in;
use std::collections::HashMap;
use crate::admin_types;
use crate::pkg::policy;
use crate::internal::bucket::lifecycle;
use crate::site_replication::replicated_expiry::{is_group_desc_replicated, is_iam_policy_replicated, is_ilm_exp_rule_replicated, is_policy_mapping_replicated, is_user_info_replicated, parse_expiry_rule};
use crate::site_replication::sr_bucket_meta_info::SrBucketMetaInfo;
use crate::site_replication::sr_policy::SrPolicy;
use crate::site_replication::sr_policy_mapping::SrPolicyMapping;
use crate::site_replication::sr_user_info::SrUserInfo;
use crate::site_replication::sr_group_desc::SrGroupDesc;
use crate::site_replication::sr_ilm_expiry_rule::SrILMExpiryRule;
use crate::site_replication::site_cells::SiteCells;
use crate::site_replication::site_cell_tables::SiteCellTables;
use crate::site_replication::sr_policy_stats_summary::SrPolicyStatsSummary;
use crate::site_replication::sr_user_stats_summary::SrUserStatsSummary;
use crate::site_replication::sr_group_stats_summary::SrGroupStatsSummary;
use crate::site_replication::sr_ilm_expiry_rule_stats_summary::SrILMExpiryRuleStatsSummary;
use crate::site_replication::sr_status_info::SrStatusInfo;

/// Reads the report of the peers and of this site and compiles it to the status of the whole site replication setup.
pub(super) struct SiteStatusAssembler<'assembler> {
    pub(super) options: &'assembler admin_types::SRStatusOptions,
    pub(super) reports: Vec<admin_types::SRInfo>,
    pub(super) deployment_index: HashMap<String, usize>,
    pub(super) info: SrStatusInfo,
}

impl SiteStatusAssembler<'_> {
pub(super) fn site_count(&self) -> i32 {
        self.reports.len() as i32
    }

pub(super) fn summary(&mut self, deployment_id: &str) -> &mut admin_types::SRSiteSummary {
        self.info.stats_summary.entry(deployment_id.to_string()).or_default()
    }

pub(super) fn report_of(&self, deployment_id: &str) -> &admin_types::SRInfo {
        &self.reports[self.deployment_index[deployment_id]]
    }

pub(super) fn wants(&self, entity: admin_types::SREntityType, requested: bool) -> bool {
        requested || self.options.entity == entity
    }

pub(super) fn assemble(&mut self, tables: &SiteCellTables) {
        self.info.stats_summary = HashMap::with_capacity(self.reports.len());
        if self.wants(admin_types::SR_USER_ENTITY, self.options.users) {
            self.summarize_user_policy_mappings(&tables.user_policies);
            self.summarize_user_infos(&tables.user_infos);
        }
        if self.wants(admin_types::SR_GROUP_ENTITY, self.options.groups) {
            self.summarize_group_policy_mappings(&tables.group_policies);
            self.summarize_group_descriptions(&tables.group_descriptions);
        }
        if self.wants(admin_types::SR_POLICY_ENTITY, self.options.policies) {
            self.summarize_policies(&tables.policies);
        }
        if self.wants(admin_types::SR_BUCKET_ENTITY, self.options.buckets) {
            self.summarize_buckets(&tables.buckets);
        }
        if self.wants(admin_types::SRILM_EXPIRY_RULE_ENTITY, self.options.ilm_expiry_rules) {
            self.summarize_ilm_expiry_rules(&tables.ilm_expiry_rules);
        }
        if self.options.peer_state {
            self.info.peer_states = HashMap::with_capacity(self.reports.len());
            for report in self.reports.iter() {
                self.info.peer_states.insert(report.deployment_id.clone(), report.state.clone());
            }
        }
    }

pub(super) fn summarize_user_policy_mappings(&mut self, table: &SiteCells<SrPolicyMapping>) {
        for (user, cells) in table.iter() {
            self.summarize_user_policy_mappings_entry(user, cells);
        }
    }

pub(super) fn summarize_user_policy_mappings_entry(&mut self, user: &str, cells: &[SrPolicyMapping]) {
        let site_count = self.site_count();
        self.info.user_stats.entry(user.to_string()).or_default();
        let policy_mappings: Vec<admin_types::SRPolicyMapping> = cells.iter().map(|cell| cell.sr_policy_mapping.clone()).collect();
        for cell in cells.iter() {
            self.summary(&cell.deployment_id).total_user_policy_mapping_count += 1;
        }
        let mismatch = !is_policy_mapping_replicated(policy_mappings.len() as i32, site_count, &policy_mappings);
        for cell in cells.iter() {
            let has_user = self.report_of(&cell.deployment_id).user_policies.contains_key(user);
            let site_stats = SrUserStatsSummary {
                sr_user_stats_summary: admin_types::SRUserStatsSummary {
                    policy_mismatch: mismatch,
                    has_user,
                    has_policy_mapping: !cell.policy.is_empty(),
                    ..Default::default()
                },
                user_policy: cell.clone(),
                ..Default::default()
            };
            self.info.user_stats.entry(user.to_string()).or_default().insert(cell.deployment_id.clone(), site_stats);
            if (!mismatch || self.options.entity != admin_types::SR_USER_ENTITY) && !cell.is_group {
                self.summary(&cell.deployment_id).replicated_user_policy_mappings += 1;
            }
        }
    }

pub(super) fn summarize_user_infos(&mut self, table: &SiteCells<SrUserInfo>) {
        for (user, cells) in table.iter() {
            self.summarize_user_infos_entry(user, cells);
        }
    }

pub(super) fn summarize_user_infos_entry(&mut self, user: &str, cells: &[SrUserInfo]) {
        let site_count = self.site_count();
        let user_infos: Vec<admin_types::UserInfo> = cells.iter().map(|cell| cell.user_info.clone()).collect();
        for cell in cells.iter() {
            self.summary(&cell.deployment_id).total_users_count += 1;
        }
        let mismatch = !is_user_info_replicated(user_infos.len() as i32, site_count, &user_infos);
        for cell in cells.iter() {
            let has_user = self.report_of(&cell.deployment_id).user_info_map.contains_key(user);
            let site_stats_map = self.info.user_stats.entry(user.to_string()).or_default();
            let mut site_stats = site_stats_map.get(&cell.deployment_id).cloned().unwrap_or_else(|| SrUserStatsSummary {
                sr_user_stats_summary: admin_types::SRUserStatsSummary { has_user, ..Default::default() },
                ..Default::default()
            });
            site_stats.user_info_mismatch = mismatch;
            site_stats.user_info = cell.clone();
            site_stats_map.insert(cell.deployment_id.clone(), site_stats);
            if !mismatch || self.options.entity != admin_types::SR_USER_ENTITY {
                self.summary(&cell.deployment_id).replicated_users += 1;
            }
        }
    }

pub(super) fn summarize_group_policy_mappings(&mut self, table: &SiteCells<SrPolicyMapping>) {
        for (group, cells) in table.iter() {
            self.summarize_group_policy_mappings_entry(group, cells);
        }
    }

pub(super) fn summarize_group_policy_mappings_entry(&mut self, group: &str, cells: &[SrPolicyMapping]) {
        let site_count = self.site_count();
        let policy_mappings: Vec<admin_types::SRPolicyMapping> = cells.iter().map(|cell| cell.sr_policy_mapping.clone()).collect();
        for cell in cells.iter() {
            self.summary(&cell.deployment_id).total_group_policy_mapping_count += 1;
        }
        let mismatch = !is_policy_mapping_replicated(policy_mappings.len() as i32, site_count, &policy_mappings);
        self.info.group_stats.entry(group.to_string()).or_default();
        for cell in cells.iter() {
            let has_group = self.report_of(&cell.deployment_id).group_policies.contains_key(group);
            let site_stats = SrGroupStatsSummary {
                sr_group_stats_summary: admin_types::SRGroupStatsSummary {
                    policy_mismatch: mismatch,
                    has_group,
                    has_policy_mapping: !cell.policy.is_empty(),
                    deployment_id: cell.deployment_id.clone(),
                    ..Default::default()
                },
                group_policy: cell.clone(),
                ..Default::default()
            };
            self.info.group_stats.entry(group.to_string()).or_default().insert(cell.deployment_id.clone(), site_stats);
            if !mismatch && self.options.entity != admin_types::SR_GROUP_ENTITY {
                self.summary(&cell.deployment_id).replicated_group_policy_mappings += 1;
            }
        }
    }

pub(super) fn summarize_group_descriptions(&mut self, table: &SiteCells<SrGroupDesc>) {
        for (group, cells) in table.iter() {
            self.summarize_group_descriptions_entry(group, cells);
        }
    }

pub(super) fn summarize_group_descriptions_entry(&mut self, group: &str, cells: &[SrGroupDesc]) {
        let site_count = self.site_count();
        let descriptions: Vec<admin_types::GroupDesc> = cells.iter().map(|cell| cell.group_desc.clone()).collect();
        for cell in cells.iter() {
            self.summary(&cell.deployment_id).total_groups_count += 1;
        }
        let mismatch = !is_group_desc_replicated(descriptions.len() as i32, site_count, &descriptions);
        for cell in cells.iter() {
            let has_group = self.report_of(&cell.deployment_id).group_desc_map.contains_key(group);
            let site_stats_map = self.info.group_stats.entry(group.to_string()).or_default();
            let mut site_stats = site_stats_map.get(&cell.deployment_id).cloned().unwrap_or_else(|| SrGroupStatsSummary {
                sr_group_stats_summary: admin_types::SRGroupStatsSummary { has_group, ..Default::default() },
                ..Default::default()
            });
            site_stats.group_desc_mismatch = mismatch;
            site_stats.group_desc = cell.clone();
            site_stats_map.insert(cell.deployment_id.clone(), site_stats);
            if !mismatch && self.options.entity != admin_types::SR_GROUP_ENTITY {
                self.summary(&cell.deployment_id).replicated_groups += 1;
            }
        }
    }

pub(super) fn summarize_policies(&mut self, table: &SiteCells<SrPolicy>) {
        for (policy_name, cells) in table.iter() {
            self.summarize_policies_entry(policy_name, cells);
        }
    }

pub(super) fn summarize_policies_entry(&mut self, policy_name: &str, cells: &[SrPolicy]) {
        let site_count = self.site_count();
        let mut policies: Vec<policy::Policy> = Vec::new();
        for cell in cells.iter() {
            let Ok(parsed) = policy::parse_config(cell.policy.as_slice()) else { continue };
            // a site that runs the original server reports a built-in in the form it can read
            policies.push(whole_built_in(policy_name, parsed));
            self.summary(&cell.deployment_id).total_iam_policies_count += 1;
        }
        self.info.policy_stats.entry(policy_name.to_string()).or_default();
        let mismatch = !is_iam_policy_replicated(policies.len() as i32, site_count, &policies);
        for cell in cells.iter() {
            let has_policy = self.report_of(&cell.deployment_id).policies.contains_key(policy_name);
            let site_stats = SrPolicyStatsSummary {
                sr_policy_stats_summary: admin_types::SRPolicyStatsSummary { policy_mismatch: mismatch, has_policy, ..Default::default() },
                policy: cell.clone(),
                ..Default::default()
            };
            self.info.policy_stats.entry(policy_name.to_string()).or_default().insert(cell.deployment_id.clone(), site_stats);
            if !mismatch && self.options.entity != admin_types::SR_POLICY_ENTITY {
                self.summary(&cell.deployment_id).replicated_iam_policies += 1;
            }
        }
    }

pub(super) fn summarize_ilm_expiry_rules(&mut self, table: &SiteCells<SrILMExpiryRule>) {
        for (rule_id, cells) in table.iter() {
            self.summarize_ilm_expiry_rules_entry(rule_id, cells);
        }
    }

pub(super) fn summarize_ilm_expiry_rules_entry(&mut self, rule_id: &str, cells: &[SrILMExpiryRule]) {
        let site_count = self.site_count();
        let mut rules: Vec<lifecycle::Rule> = Vec::new();
        for cell in cells.iter() {
            let Ok(rule) = parse_expiry_rule(&cell.ilm_rule) else { continue };
            rules.push(rule);
            self.summary(&cell.deployment_id).total_ilm_expiry_rules_count += 1;
        }
        self.info.ilm_expiry_rules_stats.entry(rule_id.to_string()).or_default();
        let mismatch = !is_ilm_exp_rule_replicated(rules.len() as i32, site_count, &rules);
        for cell in cells.iter() {
            let has_rule = self.report_of(&cell.deployment_id).ilm_expiry_rules.contains_key(rule_id);
            let site_stats = SrILMExpiryRuleStatsSummary {
                srilm_expiry_stats_summary: admin_types::SRILMExpiryStatsSummary {
                    ilm_expiry_rule_mismatch: mismatch,
                    has_ilm_expiry_rules: has_rule,
                    ..Default::default()
                },
            };
            self.info.ilm_expiry_rules_stats.entry(rule_id.to_string()).or_default().insert(cell.deployment_id.clone(), site_stats);
            if !mismatch && self.options.entity != admin_types::SRILM_EXPIRY_RULE_ENTITY {
                self.summary(&cell.deployment_id).replicated_ilm_expiry_rules += 1;
            }
        }
    }

pub(super) fn summarize_buckets(&mut self, table: &SiteCells<SrBucketMetaInfo>) {
        for (bucket, cells) in table.iter() {
            self.summarize_buckets_entry(table, bucket, cells);
        }
    }
}
