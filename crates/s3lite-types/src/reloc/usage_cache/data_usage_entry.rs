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
use crate::reloc::usage_cache::scanner_log::new_all_tier_stats;
use crate::reloc::usage_cache::size_summary::SizeSummary;
use crate::reloc::usage_cache::data_usage_hash::DataUsageHash;
use crate::reloc::usage_cache::size_histogram::SizeHistogram;
use crate::reloc::usage_cache::versions_histogram::VersionsHistogram;
use crate::reloc::usage_cache::all_tier_stats::AllTierStats;
use crate::reloc::usage_cache::data_usage_hash_map::DataUsageHashMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageEntry")]
pub struct DataUsageEntry {
    #[serde(rename = "ch", default)]
    pub children: DataUsageHashMap,
    // These fields do no include any children.
    #[serde(rename = "sz", default)]
    pub size: i64,
    #[serde(rename = "os", default)]
    pub objects: u64,
    #[serde(rename = "vs", default)]
    pub versions: u64, // Versions that are not delete markers.
    #[serde(rename = "dms", default)]
    pub delete_markers: u64,
    #[serde(rename = "szs", default)]
    pub obj_sizes: SizeHistogram,
    #[serde(rename = "vh", default)]
    pub obj_versions: VersionsHistogram,
    #[serde(rename = "ats", default, skip_serializing_if = "Option::is_none")]
    pub all_tier_stats: Option<Box<AllTierStats>>,
    #[serde(rename = "c", default)]
    pub compacted: bool,
}

impl DataUsageEntry {
pub fn add_sizes(&mut self, summary: &SizeSummary) {
        let data_usage_entry = self;
        data_usage_entry.size += summary.total_size;
        data_usage_entry.versions += summary.versions;
        data_usage_entry.delete_markers += summary.delete_markers;
        data_usage_entry.obj_sizes.add(summary.total_size);
        data_usage_entry.obj_versions.add(summary.versions);

        if summary.tiers.len() != 0 {
            if data_usage_entry.all_tier_stats.is_none() {
                data_usage_entry.all_tier_stats = Some(new_all_tier_stats());
            }
            data_usage_entry.all_tier_stats.as_mut().unwrap().add_sizes(&summary.tiers);
        }
    }

// merge other data usage entry into this, excluding children.
    pub fn merge(&mut self, other: DataUsageEntry) {
        let data_usage_entry = self;
        data_usage_entry.objects += other.objects;
        data_usage_entry.versions += other.versions;
        data_usage_entry.delete_markers += other.delete_markers;
        data_usage_entry.size += other.size;

        for (i, value) in other.obj_sizes.0.iter().enumerate() {
            data_usage_entry.obj_sizes.0[i] += *value;
        }

        for (i, value) in other.obj_versions.0.iter().enumerate() {
            data_usage_entry.obj_versions.0[i] += *value;
        }

        if other.all_tier_stats.as_ref().is_some_and(|stats| stats.tiers.len() != 0) {
            if data_usage_entry.all_tier_stats.is_none() {
                data_usage_entry.all_tier_stats = Some(new_all_tier_stats());
            }
            data_usage_entry.all_tier_stats.as_mut().unwrap().merge(other.all_tier_stats.as_ref().unwrap());
        }
    }
}

impl DataUsageEntry {
// addChild will add a child based on its hash.
    // If it already exists it will not be added again.
    pub fn add_child(&mut self, hash: &DataUsageHash) {
        let data_usage_entry = self;
        if data_usage_entry.children.contains(&hash.key()) {
            return;
        }
        data_usage_entry.children.insert(hash.key());
    }

// Create a clone of the entry.
    pub fn clone_(&self) -> DataUsageEntry {
        let mut data_usage_entry = self.clone();
        // We operate on a copy from the receiver.
        let ch: DataUsageHashMap = self.children.iter().cloned().collect();
        data_usage_entry.children = ch;

        if let Some(ats) = &self.all_tier_stats {
            data_usage_entry.all_tier_stats = Some(ats.clone_());
        }
        data_usage_entry
    }
}
