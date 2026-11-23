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
use crate::reloc::usage_cache::constants::DATA_USAGE_ROOT;
use crate::reloc::usage_cache::data_usage_hash::DataUsageHash;
use crate::reloc::usage_cache::data_usage_entry::DataUsageEntry;
use crate::reloc::usage_cache::all_tier_stats::AllTierStats;
use crate::reloc::usage_cache::data_usage_cache::DataUsageCache;
use crate::reloc::usage_cache::compact_leaf::CompactLeaf;

// cmd::scannerLogIf: logs `err` under the "scanner" subsystem.
pub(crate) fn scanner_log_if(ctx: &Ctx, error: impl s3lite_logger::internal::logger::AsLogErr, err_kind: &[&str]) {
    s3lite_logger::internal::logger::log_if(ctx, "scanner", error, err_kind);
}

// cmd::scannerLogOnceIf: logs `err` under the "scanner" subsystem once per `id`.
pub(crate) fn scanner_log_once_if(ctx: &Ctx, error: impl s3lite_logger::internal::logger::AsLogErr, id: &str, err_kind: &[&str]) {
    s3lite_logger::internal::logger::log_once_if(ctx, "scanner", error, id, err_kind);
}

pub fn new_all_tier_stats() -> Box<AllTierStats> {
    Box::new(AllTierStats {
        tiers: HashMap::new(),
    })
}

// collectCompactLeaves adds `path` and, recursively, all of its descendants that have children.
pub(super) fn collect_compact_leaves(cache: &DataUsageCache, leaves: &mut Vec<CompactLeaf>, path: DataUsageHash) {
    let Some(entry) = cache.cache.get(&path.key()) else {
        return;
    };
    if entry.children.len() == 0 {
        return;
    }
    let size = cache.size_recursive(&path.key()).unwrap();
    leaves.push(CompactLeaf { objects: size.objects, path: path });
    for ch in entry.children.iter() {
        collect_compact_leaves(cache, leaves, DataUsageHash(ch.clone()));
    }
}

// markReachable records the keys of all descendants of `entry`.
pub(super) fn mark_reachable(cache: &HashMap<String, DataUsageEntry>, found: &mut HashSet<String>, entry: &DataUsageEntry) {
    for k in entry.children.iter() {
        found.insert(k.clone());
        if let Some(ch) = cache.get(k) {
            mark_reachable(cache, found, ch);
        }
    }
}

// readZstdPayload returns the decompressed rest of the cache file.
pub(super) fn read_zstd_payload(reader: &mut dyn Read) -> Result<Vec<u8>> {
    // Zstd compressed.
    Ok(zstd::stream::decode_all(reader)?)
}

// hashPath calculates a hash of the provided string: the root stays the root, any other path loses the slashes at its
// start and end.
pub fn hash_path(data: &str) -> DataUsageHash {
    let trimmed = if data == DATA_USAGE_ROOT { data } else { data.trim_matches('/') };
    DataUsageHash(pathx::clean(trimmed))
}
