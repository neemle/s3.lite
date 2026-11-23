use s3lite_msgp as msgp;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use crate::reloc::usage_cache::{admin_types, msgp};
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_kernel::domain::kernel::{pathx, units};
use std::collections::{HashMap, HashSet};
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::mpsc;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use anyhow::anyhow;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::prelude::Result;
use std::io::{Read, Write};
use crate::reloc::usage_cache::tier_stats::TierStats;

// allTierStats is a collection of per-tier stats across all configured remote
// tiers.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "allTierStats")]
pub struct AllTierStats {
    #[serde(rename = "ts", alias = "Tiers", default)]
    pub tiers: HashMap<String, TierStats>,
}

impl AllTierStats {
pub fn add_sizes(&mut self, tiers: &HashMap<String, TierStats>) {
        for (tier, state) in tiers.iter() {
            let current = self.tiers.get(tier).cloned().unwrap_or_default();
            self.tiers.insert(tier.clone(), current.add(state.clone()));
        }
    }

pub fn merge(&mut self, other: &AllTierStats) {
        for (tier, state) in other.tiers.iter() {
            let current = self.tiers.get(tier).cloned().unwrap_or_default();
            self.tiers.insert(tier.clone(), current.add(state.clone()));
        }
    }

// clone: nil receiver handled by callers via Option
    pub fn clone_(&self) -> Box<AllTierStats> {
        let mut destination = self.clone();
        destination.tiers = HashMap::with_capacity(self.tiers.len());
        for (k, value) in self.tiers.iter() {
            destination.tiers.insert(k.clone(), value.clone());
        }
        Box::new(destination)
    }

pub fn populate_stats(&self, stats: &mut HashMap<String, admin_types::TierStats>) {
        // Update stats for tiers as they become available.
        for (tier, state) in self.tiers.iter() {
            stats.insert(
                tier.clone(),
                admin_types::TierStats {
                    total_size: state.total_size,
                    num_versions: state.num_versions as _,
                    num_objects: state.num_objects as _,
                    ..Default::default()
                },
            );
        }
    }
}
