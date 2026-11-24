use crate::{admin_types, time_is_zero};
use std::collections::HashMap;
use s3lite_time::Timestamp;
use crate::site_replication::sr_bucket_meta_info::SrBucketMetaInfo;
use crate::site_replication::sr_bucket_stats_summary::SrBucketStatsSummary;

/// The bucket ILM expiry configuration with the latest update among the sites.
#[derive(Default)]
pub(super) struct LatestIlmExpiryConfig {
    pub(super) deployment_id: String,
    pub(super) updated_at: Timestamp,
    pub(super) config: Option<String>,
}

impl LatestIlmExpiryConfig {
pub(super) fn pick(bucket_stats: &HashMap<String, SrBucketStatsSummary>) -> Self {
        let mut latest = Self::default();
        // In the order of the ids, so that the site that is taken does not depend on the order of the map.
        let mut sites: Vec<(&String, &SrBucketStatsSummary)> = bucket_stats.iter().collect();
        sites.sort_by(|left, right| left.0.cmp(right.0));
        for (deployment_id, summary) in sites {
            if time_is_zero(&latest.updated_at) {
                latest.take(deployment_id, &summary.meta);
            }
            // avoid considering just created buckets as latest. Perhaps this site
            // just joined cluster replication and yet to be sync'd
            if summary.meta.created_at == summary.meta.expiry_lc_config_updated_at {
                continue;
            }
            if summary.meta.expiry_lc_config_updated_at > latest.updated_at {
                latest.take(deployment_id, &summary.meta);
            }
        }
        latest
    }

fn take(&mut self, deployment_id: &str, meta: &SrBucketMetaInfo) {
        self.updated_at = meta.expiry_lc_config_updated_at;
        self.deployment_id = deployment_id.to_string();
        self.config = meta.expiry_lc_config.clone();
    }

/// The event that carries the configuration to a site.
    pub(super) fn bucket_meta_item(&self, bucket: &str) -> admin_types::SRBucketMeta {
        admin_types::SRBucketMeta {
            type_: admin_types::SR_BUCKET_META_LC_CONFIG.to_string(),
            bucket: bucket.to_string(),
            expiry_lc_config: self.config.clone(),
            updated_at: self.updated_at,
            ..Default::default()
        }
    }

/// Whether the site has this configuration already.
    pub(super) fn is_held_by(&self, meta: &SrBucketMetaInfo) -> bool {
        matches!((&self.config, &meta.expiry_lc_config), (Some(latest), Some(current)) if latest.to_lowercase() == current.to_lowercase())
    }
}
