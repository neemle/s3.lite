use crate::CORS_REPLICATION_LIVE;
use crate::REPLICATION_STATUS_FIELD;
use s3lite_types::cmd::RemoteTargetConnectionErr;
use anyhow::Result;
use crate::SiteReplicationSys;
use crate::SrBucketMetaInfo;
use crate::SrBucketStatsSummary;
use crate::SrGroupDesc;
use crate::SrGroupStatsSummary;
use crate::SrILMExpiryRule;
use crate::SrILMExpiryRuleStatsSummary;
use crate::SrPolicy;
use crate::SrPolicyMapping;
use crate::SrPolicyStatsSummary;
use crate::SrState;
use crate::SrStatusInfo;
use crate::SrUserInfo;
use crate::SrUserStatsSummary;
use anyhow::anyhow;
use crate::are_cors_replication_states_equal;
use crate::cors_replication_state_from_info;
use crate::get_site_client;
use crate::is_bkt_policy_replicated;
use crate::is_bkt_quota_cfg_replicated;
use crate::is_bkt_repl_cfg_replicated;
use crate::is_group_desc_replicated;
use crate::is_iam_policy_replicated;
use crate::is_ilm_exp_rule_replicated;
use crate::is_policy_mapping_replicated;
use crate::is_replicated;
use crate::is_user_info_replicated;
use s3lite_service_core::cmd::parse_bucket_quota;
use crate::parse_expiry_rule;
use s3lite_service_core::cmd::repl_log_once_if;
use s3lite_service_core::cmd::time_is_zero;
use std::collections::HashMap;
use std::sync::Arc;
use s3lite_admin_types as admin_types;
use s3lite_s3client::pkg::set;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::replication as sreplication;
use s3lite_policy::domain::policy;
use futures::FutureExt;
use s3lite_admin_types::gomap::GoMap;

/// For every entity (bucket, policy, user, ...) one cell per site, in the order of the site reports.
type SiteCells<Cell> = HashMap<String, Vec<Cell>>;

/// Fills `table` with one cell per site for every entity name that any site reports. `entities` selects the entity map of a
/// site report; `make_cell` builds a cell from the entity name, the entity of that site (`None` when the site lacks it) and the
/// deployment id of the site.
fn collect_site_cells<Entity, Cell: Clone + Default>(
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

/// The per site cells of every entity kind of a status request.
#[derive(Default)]
struct SiteCellTables {
    buckets: SiteCells<SrBucketMetaInfo>,
    policies: SiteCells<SrPolicy>,
    user_policies: SiteCells<SrPolicyMapping>,
    group_policies: SiteCells<SrPolicyMapping>,
    user_infos: SiteCells<SrUserInfo>,
    group_descriptions: SiteCells<SrGroupDesc>,
    ilm_expiry_rules: SiteCells<SrILMExpiryRule>,
}

impl SiteCellTables {
    fn collect(reports: &[admin_types::SRInfo]) -> Self {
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

/// Which site a bucket configuration was read from, for the log of configurations that do not parse.
struct BucketConfigSource<'source> {
    bucket: &'source str,
    deployment_id: &'source str,
}

impl BucketConfigSource<'_> {
    fn log_invalid(&self, config_type: &str, err: anyhow::Error) {
        repl_log_once_if(
            &GLOBAL_CONTEXT,
            anyhow!("unable to parse {} metadata for bucket {} from site {}: {}", config_type, self.bucket, self.deployment_id, err),
            &format!("site-replication-status-{}-{}-{}", config_type, self.bucket, self.deployment_id),
            &[],
        );
    }

    /// Decodes a base64 encoded configuration, logging the failure.
    fn decode(&self, config_type: &str, encoded: &str) -> Option<Vec<u8>> {
        match base64::engine::general_purpose::STANDARD.decode(encoded) {
            Ok(document) => Some(document),
            Err(err) => {
                self.log_invalid(config_type, err.into());
                None
            }
        }
    }
}

/// What the sites report for one bucket configuration that is compared by its content (tags, object lock, SSE, versioning):
/// the distinct contents and which sites have it.
struct ContentTally {
    present: Vec<bool>,
    count: i32,
    distinct: set::StringSet,
}

impl ContentTally {
    fn new(site_count: usize) -> Self {
        Self { present: vec![false; site_count], count: 0, distinct: set::new_string_set() }
    }

    fn record(&mut self, site_index: usize, content: &[u8]) {
        self.present[site_index] = true;
        self.count += 1;
        let content = String::from_utf8_lossy(content).to_string();
        if !self.distinct.includes(&content) {
            self.distinct.add_entry(content);
        }
    }

    fn record_encoded(&mut self, site_index: usize, encoded: Option<&String>, config_type: &str, source: &BucketConfigSource<'_>) {
        if let Some(document) = encoded.and_then(|encoded| source.decode(config_type, encoded)) {
            self.record(site_index, &document);
        }
    }

    fn mismatch(&self, site_count: i32) -> bool {
        !is_replicated(self.count, site_count, &self.distinct)
    }
}

/// The parsed bucket configurations of the sites, `None` for a site that has none or whose configuration does not parse.
struct ParsedConfigs<Config> {
    parsed: Vec<Option<Config>>,
}

impl<Config> ParsedConfigs<Config> {
    fn new(site_count: usize) -> Self {
        Self { parsed: (0..site_count).map(|_| None).collect() }
    }

    fn has(&self, site_index: usize) -> bool {
        self.parsed[site_index].is_some()
    }

    fn count(&self) -> i32 {
        self.parsed.iter().filter(|config| config.is_some()).count() as i32
    }
}

/// The comparison of one bucket configuration across the sites.
#[derive(Default)]
struct BucketMismatches {
    tags: bool,
    object_lock: bool,
    sse: bool,
    cors: bool,
    versioning: bool,
    policy: bool,
    replication: bool,
    quota: bool,
}

/// The configurations of one bucket as the sites report them.
struct BucketConfigTally<'tally> {
    bucket: &'tally str,
    site_count: usize,
    tags: ContentTally,
    object_lock: ContentTally,
    sse: ContentTally,
    versioning: ContentTally,
    policies: ParsedConfigs<policy::BucketPolicy>,
    replication: ParsedConfigs<sreplication::Config>,
    quota: ParsedConfigs<admin_types::BucketQuota>,
    cors: ParsedConfigs<()>,
    mismatches: BucketMismatches,
}

impl<'tally> BucketConfigTally<'tally> {
    fn collect(bucket: &'tally str, cells: &[SrBucketMetaInfo]) -> Self {
        let site_count = cells.len();
        let mut tally = Self {
            bucket,
            site_count,
            tags: ContentTally::new(site_count),
            object_lock: ContentTally::new(site_count),
            sse: ContentTally::new(site_count),
            versioning: ContentTally::new(site_count),
            policies: ParsedConfigs::new(site_count),
            replication: ParsedConfigs::new(site_count),
            quota: ParsedConfigs::new(site_count),
            cors: ParsedConfigs::new(site_count),
            mismatches: BucketMismatches::default(),
        };
        for (site_index, cell) in cells.iter().enumerate() {
            tally.read_site(site_index, cell);
        }
        tally.mismatches = tally.compare(cells);
        tally
    }

    fn read_site(&mut self, site_index: usize, cell: &SrBucketMetaInfo) {
        let source = BucketConfigSource { bucket: self.bucket, deployment_id: &cell.deployment_id };
        self.read_replication(site_index, cell, &source);
        self.versioning.record_encoded(site_index, cell.versioning.as_ref(), "versioning", &source);
        self.read_quota(site_index, cell, &source);
        self.tags.record_encoded(site_index, cell.tags.as_ref(), "tags", &source);
        if !cell.policy.is_empty() {
            match policy::parse_bucket_policy_config(cell.policy.as_slice(), self.bucket) {
                Ok(bucket_policy) => self.policies.parsed[site_index] = Some(bucket_policy),
                Err(err) => source.log_invalid("policy", err),
            }
        }
        self.object_lock.record_encoded(site_index, cell.object_lock_config.as_ref(), "object-lock", &source);
        self.sse.record_encoded(site_index, cell.sse_config.as_ref(), "sse", &source);
        match cors_replication_state_from_info(&cell.sr_bucket_info) {
            Err(err) => source.log_invalid("cors", err),
            Ok(cors_state) if cors_state.kind == CORS_REPLICATION_LIVE => self.cors.parsed[site_index] = Some(()),
            Ok(_) => {}
        }
    }

    fn read_replication(&mut self, site_index: usize, cell: &SrBucketMetaInfo, source: &BucketConfigSource<'_>) {
        let Some(document) = cell.replication_config.as_ref().and_then(|encoded| source.decode("replication", encoded)) else {
            return;
        };
        match sreplication::parse_config(&mut &document[..]) {
            Ok(config) => self.replication.parsed[site_index] = Some(config),
            Err(err) => source.log_invalid("replication", err),
        }
    }

    fn read_quota(&mut self, site_index: usize, cell: &SrBucketMetaInfo, source: &BucketConfigSource<'_>) {
        let Some(document) = cell.quota_config.as_ref().and_then(|encoded| source.decode("quota", encoded)) else {
            return;
        };
        match parse_bucket_quota(self.bucket, &document) {
            Ok(config) if config != admin_types::BucketQuota::default() => self.quota.parsed[site_index] = Some(config),
            Ok(_) => {}
            Err(err) => source.log_invalid("quota", err),
        }
    }

    fn compare(&self, cells: &[SrBucketMetaInfo]) -> BucketMismatches {
        let site_count = self.site_count as i32;
        BucketMismatches {
            tags: self.tags.mismatch(site_count),
            object_lock: self.object_lock.mismatch(site_count),
            sse: self.sse.mismatch(site_count),
            cors: !are_cors_replication_states_equal(cells),
            versioning: self.versioning.mismatch(site_count),
            policy: !is_bkt_policy_replicated(site_count, &self.policies.parsed),
            replication: !is_bkt_repl_cfg_replicated(site_count, &self.replication.parsed),
            quota: !is_bkt_quota_cfg_replicated(site_count, &self.quota.parsed),
        }
    }
}

/// Reads the report of the peers and of this site and compiles it to the status of the whole site replication setup.
struct SiteStatusAssembler<'assembler> {
    options: &'assembler admin_types::SRStatusOptions,
    reports: Vec<admin_types::SRInfo>,
    deployment_index: HashMap<String, usize>,
    info: SrStatusInfo,
}

impl SiteStatusAssembler<'_> {
    fn site_count(&self) -> i32 {
        self.reports.len() as i32
    }

    fn summary(&mut self, deployment_id: &str) -> &mut admin_types::SRSiteSummary {
        self.info.stats_summary.entry(deployment_id.to_string()).or_default()
    }

    fn report_of(&self, deployment_id: &str) -> &admin_types::SRInfo {
        &self.reports[self.deployment_index[deployment_id]]
    }

    fn wants(&self, entity: admin_types::SREntityType, requested: bool) -> bool {
        requested || self.options.entity == entity
    }

    fn assemble(&mut self, tables: &SiteCellTables) {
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

    fn summarize_user_policy_mappings(&mut self, table: &SiteCells<SrPolicyMapping>) {
        for (user, cells) in table.iter() {
            self.summarize_user_policy_mappings_entry(user, cells);
        }
    }

    fn summarize_user_policy_mappings_entry(&mut self, user: &str, cells: &[SrPolicyMapping]) {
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

    fn summarize_user_infos(&mut self, table: &SiteCells<SrUserInfo>) {
        for (user, cells) in table.iter() {
            self.summarize_user_infos_entry(user, cells);
        }
    }

    fn summarize_user_infos_entry(&mut self, user: &str, cells: &[SrUserInfo]) {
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

    fn summarize_group_policy_mappings(&mut self, table: &SiteCells<SrPolicyMapping>) {
        for (group, cells) in table.iter() {
            self.summarize_group_policy_mappings_entry(group, cells);
        }
    }

    fn summarize_group_policy_mappings_entry(&mut self, group: &str, cells: &[SrPolicyMapping]) {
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

    fn summarize_group_descriptions(&mut self, table: &SiteCells<SrGroupDesc>) {
        for (group, cells) in table.iter() {
            self.summarize_group_descriptions_entry(group, cells);
        }
    }

    fn summarize_group_descriptions_entry(&mut self, group: &str, cells: &[SrGroupDesc]) {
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

    fn summarize_policies(&mut self, table: &SiteCells<SrPolicy>) {
        for (policy_name, cells) in table.iter() {
            self.summarize_policies_entry(policy_name, cells);
        }
    }

    fn summarize_policies_entry(&mut self, policy_name: &str, cells: &[SrPolicy]) {
        let site_count = self.site_count();
        let mut policies: Vec<policy::Policy> = Vec::new();
        for cell in cells.iter() {
            let Ok(parsed) = policy::parse_config(cell.policy.as_slice()) else { continue };
            policies.push(parsed);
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

    fn summarize_ilm_expiry_rules(&mut self, table: &SiteCells<SrILMExpiryRule>) {
        for (rule_id, cells) in table.iter() {
            self.summarize_ilm_expiry_rules_entry(rule_id, cells);
        }
    }

    fn summarize_ilm_expiry_rules_entry(&mut self, rule_id: &str, cells: &[SrILMExpiryRule]) {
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

    fn summarize_buckets(&mut self, table: &SiteCells<SrBucketMetaInfo>) {
        for (bucket, cells) in table.iter() {
            self.summarize_buckets_entry(table, bucket, cells);
        }
    }

    fn summarize_buckets_entry(&mut self, table: &SiteCells<SrBucketMetaInfo>, bucket: &str, cells: &[SrBucketMetaInfo]) {
        let tally = BucketConfigTally::collect(bucket, cells);
        for (site_index, cell) in cells.iter().enumerate() {
            self.add_bucket_totals(site_index, cell, &tally);
        }
        self.info.bucket_stats.insert(bucket.to_string(), HashMap::with_capacity(cells.len()));
        for (site_index, cell) in cells.iter().enumerate() {
            let site_stats = self.bucket_site_stats(table, site_index, cell, &tally);
            self.info.bucket_stats.entry(bucket.to_string()).or_default().insert(cell.deployment_id.clone(), site_stats);
        }
        for cell in cells.iter() {
            self.add_replicated_counts(&cell.deployment_id, &tally);
        }
    }

    /// Counts the bucket and its configurations in the totals of the site.
    fn add_bucket_totals(&mut self, site_index: usize, cell: &SrBucketMetaInfo, tally: &BucketConfigTally<'_>) {
        let site_count = self.reports.len();
        let summary = self.summary(&cell.deployment_id);
        // increment total number of replicated buckets
        if tally.site_count == site_count {
            summary.replicated_buckets += 1;
        }
        summary.total_buckets_count += 1;
        summary.total_tags_count += i64::from(tally.tags.present[site_index]);
        summary.total_lock_config_count += i64::from(tally.object_lock.present[site_index]);
        summary.total_sse_config_count += i64::from(tally.sse.present[site_index]);
        summary.total_cors_config_count += i64::from(tally.cors.has(site_index));
        summary.total_versioning_config_count += i64::from(tally.versioning.present[site_index]);
        summary.total_bucket_policies_count += i64::from(tally.policies.has(site_index));
        summary.total_quota_config_count += i64::from(tally.quota.has(site_index));
    }

    fn bucket_site_stats(
        &self,
        table: &SiteCells<SrBucketMetaInfo>,
        site_index: usize,
        cell: &SrBucketMetaInfo,
        tally: &BucketConfigTally<'_>,
    ) -> SrBucketStatsSummary {
        let mismatches = &tally.mismatches;
        let deployment_position = self.deployment_index[&cell.deployment_id];
        let (has_bucket, is_bucket_marked_deleted) = self.reports[deployment_position].buckets.get(&cell.bucket).map_or((false, false), |bucket_info| {
            let marked_deleted = !time_is_zero(&bucket_info.deleted_at) && (time_is_zero(&bucket_info.created_at) || bucket_info.deleted_at > bucket_info.created_at);
            (!time_is_zero(&bucket_info.created_at), marked_deleted)
        });
        let stats = admin_types::SRBucketStatsSummary {
            deployment_id: cell.deployment_id.clone(),
            has_bucket,
            bucket_marked_deleted: is_bucket_marked_deleted,
            tag_mismatch: mismatches.tags,
            o_lock_config_mismatch: mismatches.object_lock,
            sse_config_mismatch: mismatches.sse,
            cors_cfg_mismatch: mismatches.cors,
            versioning_config_mismatch: mismatches.versioning,
            policy_mismatch: mismatches.policy,
            replication_cfg_mismatch: mismatches.replication,
            quota_cfg_mismatch: mismatches.quota,
            has_replication_cfg: tally.replication.has(site_index),
            has_tags_set: tally.tags.present[site_index],
            has_o_lock_config_set: tally.object_lock.present[site_index],
            has_policy_set: tally.policies.has(site_index),
            has_quota_cfg_set: has_bucket && tally.quota.has(site_index),
            has_sse_cfg_set: tally.sse.present[site_index],
            has_cors_cfg_set: tally.cors.has(site_index),
            ..Default::default()
        };
        let meta = table[&cell.bucket].get(deployment_position).cloned().unwrap_or_default();
        SrBucketStatsSummary { sr_bucket_stats_summary: stats, meta }
    }

    /// Counts every bucket configuration that is present and equal on all sites.
    fn add_replicated_counts(&mut self, deployment_id: &str, tally: &BucketConfigTally<'_>) {
        let site_count = self.site_count();
        let mismatches = &tally.mismatches;
        let summary = self.summary(deployment_id);
        if !mismatches.object_lock && tally.object_lock.count == site_count {
            summary.replicated_lock_config += 1;
        }
        if !mismatches.versioning && tally.versioning.count == site_count {
            summary.replicated_versioning_config += 1;
        }
        if !mismatches.sse && tally.sse.count == site_count {
            summary.replicated_sse_config += 1;
        }
        if !mismatches.cors && tally.cors.count() == site_count {
            summary.replicated_cors_config += 1;
        }
        if !mismatches.policy && tally.policies.count() == site_count {
            summary.replicated_bucket_policies += 1;
        }
        if !mismatches.tags && tally.tags.count == site_count {
            summary.replicated_tags += 1;
        }
        if !mismatches.quota && tally.quota.count() == site_count {
            summary.replicated_quota_config += 1;
        }
    }
}

impl SiteReplicationSys {
    /// Asks this site and every peer for its meta info; the reports come back in the order of the returned deployment index.
    async fn fetch_site_reports(
        &self,
        replication: &ReplState,
        obj_api: &Arc<dyn ObjectLayer>,
        options: &admin_types::SRStatusOptions,
        state: &SrState,
    ) -> Result<(Vec<admin_types::SRInfo>, HashMap<String, usize>)> {
        let deps = self.deps();
        let reports = parking_lot::Mutex::new(vec![admin_types::SRInfo::default(); state.peers.len()]);
        let deployment_index: HashMap<String, usize> = state.peers.keys().enumerate().map(|(position, deployment_id)| (deployment_id.clone(), position)).collect();

        let conc_result = state
            .conc_do(
                deps.repl,
                Some(Box::new(|| {
                    async {
                        let report = self.site_replication_meta_info(replication, obj_api, options.clone()).await?;
                        reports.lock()[deployment_index[&self.deployment_id()]] = report;
                        Ok::<(), anyhow::Error>(())
                    }
                    .boxed()
                })),
                Box::new(|deployment_id: String, peer: admin_types::PeerInfo| {
                    let (reports, deployment_index) = (&reports, &deployment_index);
                    async move {
                        let report = self.fetch_peer_report(state, &peer, options).await?;
                        reports.lock()[deployment_index[&deployment_id]] = report;
                        Ok::<(), anyhow::Error>(())
                    }
                    .boxed()
                }),
                REPLICATION_STATUS_FIELD,
            )
            .await;
        conc_result.map_err(err_sr_backend_issue)?;
        Ok((reports.into_inner(), deployment_index))
    }

    /// The meta info of a peer; a peer that cannot be reached reports as an empty site.
    async fn fetch_peer_report(&self, state: &SrState, peer: &admin_types::PeerInfo, options: &admin_types::SRStatusOptions) -> Result<admin_types::SRInfo> {
        let deps = self.deps();
        let creds = state.get_peer_creds(deps.iam)?;
        match get_site_client(deps, &peer.endpoint, &creds.access_key, &creds.secret_key) {
            Ok(site_client) => site_client.meta_info(options).await,
            Err(err) if s3lite_errkit::find::<_, RemoteTargetConnectionErr>(&err).is_some() => Ok(admin_types::SRInfo { deployment_id: peer.deployment_id.clone(), ..Default::default() }),
            Err(err) => Err(err),
        }
    }

    /// siteReplicationStatus returns the site replication status across clusters participating in site replication.
    pub async fn compute_site_replication_status(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, options: admin_types::SRStatusOptions) -> Result<SrStatusInfo> {
        let mut info = SrStatusInfo::default();
        let (state, enabled) = self.state_snapshot();
        if !enabled {
            return Ok(info);
        }
        // Local IAM reads can re-enter the replication lock. Remote work must
        // also leave topology changes free to proceed. Use one peer snapshot for
        // dispatch, result indexing and error reporting throughout this request.
        let (reports, deployment_index) = self.fetch_site_reports(replication, obj_api, &options, &state).await?;

        info.enabled = true;
        info.sites = state.peers.clone();
        info.updated_at = state.updated_at;
        let tables = SiteCellTables::collect(&reports);
        let mut assembler = SiteStatusAssembler { options: &options, reports, deployment_index, info };
        assembler.assemble(&tables);
        let mut info = assembler.info;
        if options.metrics {
            info.metrics = replication.site_replication_sys.get_site_metrics().await?;
        }

        // maximum buckets users etc seen across sites
        info.max_buckets = tables.buckets.len();
        info.max_users = tables.user_infos.len();
        info.max_groups = tables.group_descriptions.len();
        info.max_policies = tables.policies.len();
        info.max_ilm_expiry_rules = tables.ilm_expiry_rules.len();
        Ok(info)
    }
}
