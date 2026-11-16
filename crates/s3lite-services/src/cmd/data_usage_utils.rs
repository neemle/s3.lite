//! PORT OF go-src/cmd/data-usage-utils.go (169 lines)
//! The usage-info data types moved to `s3lite-types` (W3 phase 2); what needs the tier config manager or the metrics
//! descriptors stays here as the extension trait `DataUsageInfoTiers`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::madmin;

pub use s3lite_types::cmd::data_usage_utils::*;

pub trait DataUsageInfoTiers {
    fn tierStats(&self) -> Vec<madmin::TierInfo>;
    fn tierMetrics(&self) -> Vec<MetricV2>;
}

impl DataUsageInfoTiers for DataUsageInfo {
    fn tierStats(&self) -> Vec<madmin::TierInfo> {
        if self.TierStats.is_none() {
            return Vec::new(); // nil
        }

        if app().tiers.tier_config_mgr.Empty() {
            return Vec::new(); // nil
        }

        let mut ts: HashMap<String, madmin::TierStats> = HashMap::new();
        self.TierStats.as_ref().unwrap().populateStats(&mut ts);

        let mut infos: Vec<madmin::TierInfo> = Vec::with_capacity(ts.len());
        for (tier, stats) in ts.iter() {
            infos.push(madmin::TierInfo {
                Name: tier.clone(),
                Type: app().tiers.tier_config_mgr.TierType(tier),
                Stats: stats.clone(), ..Default::default()
            });
        }

        infos.sort_by(|a, b| {
            // sort.Slice less(i, j) translated to an Ordering
            if a.Type == "internal" {
                return std::cmp::Ordering::Less;
            }
            if b.Type == "internal" {
                return std::cmp::Ordering::Greater;
            }
            a.Name.cmp(&b.Name)
        });
        infos
    }

    fn tierMetrics(&self) -> Vec<MetricV2> {
        let mut metrics: Vec<MetricV2> = Vec::new();
        if self.TierStats.is_none() {
            return Vec::new(); // nil
        }
        // e.g minio_cluster_ilm_transitioned_bytes{tier="S3TIER-1"}=136314880
        //     minio_cluster_ilm_transitioned_objects{tier="S3TIER-1"}=1
        //     minio_cluster_ilm_transitioned_versions{tier="S3TIER-1"}=3
        for (tier, st) in self.TierStats.as_ref().unwrap().Tiers.iter() {
            metrics.push(MetricV2 {
                Description: getClusterTransitionedBytesMD(),
                Value: st.TotalSize as f64,
                VariableLabels: HashMap::from([("tier".to_string(), tier.clone())]),
                ..Default::default()
            });
            metrics.push(MetricV2 {
                Description: getClusterTransitionedObjectsMD(),
                Value: st.NumObjects as f64,
                VariableLabels: HashMap::from([("tier".to_string(), tier.clone())]),
                ..Default::default()
            });
            metrics.push(MetricV2 {
                Description: getClusterTransitionedVersionsMD(),
                Value: st.NumVersions as f64,
                VariableLabels: HashMap::from([("tier".to_string(), tier.clone())]),
                ..Default::default()
            });
        }

        metrics
    }
}
