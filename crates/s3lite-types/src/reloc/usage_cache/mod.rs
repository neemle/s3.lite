//! The scanner's data-usage cache (relocation step R12): `dataUsageCache` with its entries, tier statistics and
//! histograms, the msgp codecs of the cache file format and the pure helpers around them. The cache is stored in the
//! meta bucket and exchanged with peers during scans, so the encodings (cache versions 1..9, msgp keys) are contracts
//! pinned by `tests/golden_usage_cache.rs`.
//!
//! Persistence (`load` / `save` through `objectIO`) and the conversions that need object-layer types (`dui`,
//! `bucketsUsageInfo`, `tiersUsageInfo`) stay in the root crate, where they extend the types of this module through
//! extension traits with the same method names.

#![warn(unused_must_use)]

// V2..V5 entries only carry sizes, the histogram and the children: Compacted is derived (a childless entry other than
// the root was compacted).
macro_rules! legacy_cache_without_compacted_flag {
    ($($cache:ident),* $(,)?) => {
        $(
            impl LegacyUsageCache for $cache {
                fn decode(&mut self, raw: &[u8]) -> Result<()> {
                    self.unmarshal_msg(raw)?;
                    Ok(())
                }

                fn upgrade(&self, destination: &mut DataUsageCache) {
                    destination.info = self.info.clone();
                    destination.cache = HashMap::with_capacity(self.cache.len());
                    for (k, value) in self.cache.iter() {
                        let mut due = DataUsageEntry {
                            size: value.size,
                            objects: value.objects,
                            obj_sizes: value.obj_sizes.clone(),
                            children: value.children.clone(),
                            ..Default::default()
                        };
                        due.compacted = due.children.len() == 0 && *k != destination.info.name;

                        destination.cache.insert(k.clone(), due);
                    }
                }
            }
        )*
    };
}

mod r#gen;

mod scanner_log;
mod object_histogram_interval;
mod constants;
mod size_summary;
mod repl_target_size_summary;
mod replication_config;
mod data_usage_hash;
mod size_histogram_v1;
mod size_histogram;
mod versions_histogram;
mod data_usage_entry;
mod all_tier_stats;
mod tier_stats;
mod data_usage_entry_v2;
mod data_usage_entry_v3;
mod data_usage_entry_v4;
mod data_usage_entry_v5;
mod data_usage_entry_v6;
mod data_usage_entry_v7;
mod data_usage_cache;
mod data_usage_cache_flatten_root;
mod data_usage_cache_v2;
mod data_usage_cache_v3;
mod data_usage_cache_v4;
mod data_usage_cache_v5;
mod data_usage_cache_v6;
mod data_usage_cache_v7;
mod data_usage_entry_info;
mod data_usage_cache_info;
mod compact_leaf;
mod legacy_usage_cache;
mod data_usage_hash_map;
mod current_scanner_cycle;

pub(crate) use scanner_log::{scanner_log_if, scanner_log_once_if};
pub use scanner_log::{hash_path, new_all_tier_stats};
pub use object_histogram_interval::ObjectHistogramInterval;
pub use constants::{
    DATA_SCANNER_FORCE_COMPACT_AT_FOLDERS, DATA_USAGE_BUCKET_LEN, DATA_USAGE_BUCKET_LEN_V1,
    DATA_USAGE_ROOT, DATA_USAGE_VERSION_LEN, OBJECTS_HISTOGRAM_INTERVALS,
    OBJECTS_HISTOGRAM_INTERVALS_V1, OBJECTS_VERSION_COUNT_INTERVALS,
};
pub(crate) use constants::{
    DATA_USAGE_CACHE_VER_CURRENT, DATA_USAGE_CACHE_VER_V1, DATA_USAGE_CACHE_VER_V2,
    DATA_USAGE_CACHE_VER_V3, DATA_USAGE_CACHE_VER_V4, DATA_USAGE_CACHE_VER_V5,
    DATA_USAGE_CACHE_VER_V6, DATA_USAGE_CACHE_VER_V7, DATA_USAGE_CACHE_VER_V9,
};
pub use size_summary::SizeSummary;
pub use repl_target_size_summary::ReplTargetSizeSummary;
pub use replication_config::ReplicationConfig;
pub use data_usage_hash::DataUsageHash;
pub(crate) use size_histogram_v1::SizeHistogramV1;
pub use size_histogram::SizeHistogram;
pub use versions_histogram::VersionsHistogram;
pub use data_usage_entry::DataUsageEntry;
pub use all_tier_stats::AllTierStats;
pub use tier_stats::TierStats;
pub use data_usage_entry_v2::DataUsageEntryV2;
pub(crate) use data_usage_entry_v3::DataUsageEntryV3;
pub use data_usage_entry_v4::DataUsageEntryV4;
pub(crate) use data_usage_entry_v5::DataUsageEntryV5;
pub(crate) use data_usage_entry_v6::DataUsageEntryV6;
pub(crate) use data_usage_entry_v7::DataUsageEntryV7;
pub use data_usage_cache::DataUsageCache;
pub use data_usage_cache_v2::DataUsageCacheV2;
pub(crate) use data_usage_cache_v3::DataUsageCacheV3;
pub(crate) use data_usage_cache_v4::DataUsageCacheV4;
pub(crate) use data_usage_cache_v5::DataUsageCacheV5;
pub(crate) use data_usage_cache_v6::DataUsageCacheV6;
pub use data_usage_cache_v7::DataUsageCacheV7;
pub use data_usage_entry_info::DataUsageEntryInfo;
pub use data_usage_cache_info::DataUsageCacheInfo;
pub use data_usage_hash_map::DataUsageHashMap;
pub use current_scanner_cycle::CurrentScannerCycle;
pub use s3lite_ctx::Ctx;
pub(crate) use s3lite_msgp as msgp;
pub(crate) use s3lite_admin_types as admin_types;

use scanner_log::{collect_compact_leaves, mark_reachable, read_zstd_payload};
use compact_leaf::{CompactLeaf};
use legacy_usage_cache::{LegacyUsageCache};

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

legacy_cache_without_compacted_flag!(DataUsageCacheV2, DataUsageCacheV3, DataUsageCacheV4, DataUsageCacheV5);
