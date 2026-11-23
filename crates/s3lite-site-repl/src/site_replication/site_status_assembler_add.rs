use crate::{admin_types, time_is_zero};
use std::collections::HashMap;
use crate::site_replication::sr_bucket_meta_info::SrBucketMetaInfo;
use crate::site_replication::site_cells::SiteCells;
use crate::site_replication::bucket_config_tally::BucketConfigTally;
use crate::site_replication::site_status_assembler::SiteStatusAssembler;
use crate::site_replication::sr_bucket_stats_summary::SrBucketStatsSummary;

impl SiteStatusAssembler<'_> {
pub(super) fn summarize_buckets_entry(&mut self, table: &SiteCells<SrBucketMetaInfo>, bucket: &str, cells: &[SrBucketMetaInfo]) {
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
    pub(super) fn add_bucket_totals(&mut self, site_index: usize, cell: &SrBucketMetaInfo, tally: &BucketConfigTally<'_>) {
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

pub(super) fn bucket_site_stats(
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
    pub(super) fn add_replicated_counts(&mut self, deployment_id: &str, tally: &BucketConfigTally<'_>) {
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
