//! PORT OF go-src/cmd/data-usage-utils.go (169 lines)
//! The usage-info data types moved to `s3lite-types` (W3 phase 2); what needs the tier config manager or the metrics
//! descriptors stays here as the extension trait `DataUsageInfoTiers`.
#![warn(unused_must_use)]
use s3lite_types::cmd::DataUsageInfo;
use std::collections::HashMap;
use s3lite_service_core::cmd::MetricV2;
use crate::get_cluster_transitioned_bytes_md;
use crate::get_cluster_transitioned_objects_md;
use crate::get_cluster_transitioned_versions_md;
use s3lite_admin_types as admin_types;


pub trait DataUsageInfoTiers {
    fn tier_stats(&self, tiers: &TiersState) -> Vec<admin_types::TierInfo>;
    fn tier_metrics(&self) -> Vec<MetricV2>;
}

impl DataUsageInfoTiers for DataUsageInfo {
    fn tier_stats(&self, tiers: &TiersState) -> Vec<admin_types::TierInfo> {
        if self.tier_stats.is_none() {
            return Vec::new(); // nil
        }

        if tiers.tier_config_mgr.empty() {
            return Vec::new(); // nil
        }

        let mut ts: HashMap<String, admin_types::TierStats> = HashMap::new();
        self.tier_stats.as_ref().unwrap().populate_stats(&mut ts);

        let mut infos: Vec<admin_types::TierInfo> = Vec::with_capacity(ts.len());
        for (tier, stats) in ts.iter() {
            infos.push(admin_types::TierInfo {
                name: tier.clone(),
                type_: tiers.tier_config_mgr.tier_type(tier),
                stats: stats.clone(), ..Default::default()
            });
        }

        infos.sort_by(|left, right| {
            // sort.Slice less(i, j) translated to an Ordering
            if left.type_ == "internal" {
                return std::cmp::Ordering::Less;
            }
            if right.type_ == "internal" {
                return std::cmp::Ordering::Greater;
            }
            left.name.cmp(&right.name)
        });
        infos
    }

    fn tier_metrics(&self) -> Vec<MetricV2> {
        let mut metrics: Vec<MetricV2> = Vec::new();
        if self.tier_stats.is_none() {
            return Vec::new(); // nil
        }
        // e.g minio_cluster_ilm_transitioned_bytes{tier="S3TIER-1"}=136314880
        //     minio_cluster_ilm_transitioned_objects{tier="S3TIER-1"}=1
        //     minio_cluster_ilm_transitioned_versions{tier="S3TIER-1"}=3
        for (tier, state) in self.tier_stats.as_ref().unwrap().tiers.iter() {
            metrics.push(MetricV2 {
                description: get_cluster_transitioned_bytes_md(),
                value: state.total_size as f64,
                variable_labels: HashMap::from([("tier".to_string(), tier.clone())]),
                ..Default::default()
            });
            metrics.push(MetricV2 {
                description: get_cluster_transitioned_objects_md(),
                value: state.num_objects as f64,
                variable_labels: HashMap::from([("tier".to_string(), tier.clone())]),
                ..Default::default()
            });
            metrics.push(MetricV2 {
                description: get_cluster_transitioned_versions_md(),
                value: state.num_versions as f64,
                variable_labels: HashMap::from([("tier".to_string(), tier.clone())]),
                ..Default::default()
            });
        }

        metrics
    }
}
