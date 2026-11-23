use crate::{admin_types, parse_bucket_quota};
use crate::internal::bucket::replication as sreplication;
use crate::pkg::policy;
use crate::site_replication::cors_replication::{are_cors_replication_states_equal, cors_replication_state_from_info};
use crate::site_replication::replicated_expiry::{is_bkt_policy_replicated, is_bkt_quota_cfg_replicated, is_bkt_repl_cfg_replicated};
use crate::site_replication::constants::CORS_REPLICATION_LIVE;
use crate::site_replication::sr_bucket_meta_info::SrBucketMetaInfo;
use crate::site_replication::bucket_config_source::BucketConfigSource;
use crate::site_replication::content_tally::ContentTally;
use crate::site_replication::parsed_configs::ParsedConfigs;
use crate::site_replication::bucket_mismatches::BucketMismatches;

/// The configurations of one bucket as the sites report them.
pub(super) struct BucketConfigTally<'tally> {
    pub(super) bucket: &'tally str,
    pub(super) site_count: usize,
    pub(super) tags: ContentTally,
    pub(super) object_lock: ContentTally,
    pub(super) sse: ContentTally,
    pub(super) versioning: ContentTally,
    pub(super) policies: ParsedConfigs<policy::BucketPolicy>,
    pub(super) replication: ParsedConfigs<sreplication::Config>,
    pub(super) quota: ParsedConfigs<admin_types::BucketQuota>,
    pub(super) cors: ParsedConfigs<()>,
    pub(super) mismatches: BucketMismatches,
}

impl<'tally> BucketConfigTally<'tally> {
pub(super) fn collect(bucket: &'tally str, cells: &[SrBucketMetaInfo]) -> Self {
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
