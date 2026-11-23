//! The data-usage cache the scanner keeps per bucket: entries and their tier statistics, the tree operations (replace,
//! copy, compact, flatten, merge) and the cache file with its older versions.
use crate::usage_cache_tests::legacy_entry::busy_entry;

mod entry_its;
mod that_cache;
mod cache_file;
mod legacy_entry;

use entry_its::{children, entry, keys, tiers, tree};
use that_cache::{bytes_of, full_cache};
use cache_file::{compressed, histogram, legacy_file, string_array, tuple_header, version_seven_root_entry};

use s3lite_msgp as msgp;
use crate::codec_check_tests::codec;
use crate::reloc::usage_cache::{
    AllTierStats, CurrentScannerCycle, DATA_SCANNER_FORCE_COMPACT_AT_FOLDERS,
    DATA_USAGE_BUCKET_LEN, DATA_USAGE_BUCKET_LEN_V1, DATA_USAGE_CACHE_VER_CURRENT,
    DATA_USAGE_CACHE_VER_V1, DATA_USAGE_CACHE_VER_V2, DATA_USAGE_CACHE_VER_V3,
    DATA_USAGE_CACHE_VER_V4, DATA_USAGE_CACHE_VER_V5, DATA_USAGE_CACHE_VER_V6,
    DATA_USAGE_CACHE_VER_V7, DATA_USAGE_CACHE_VER_V9, DATA_USAGE_VERSION_LEN, DataUsageCache,
    DataUsageCacheInfo, DataUsageCacheV2, DataUsageCacheV3, DataUsageCacheV4, DataUsageCacheV5,
    DataUsageCacheV6, DataUsageCacheV7, DataUsageEntry, ReplicationConfig, SizeHistogram,
    SizeSummary, TierStats, VersionsHistogram, hash_path, new_all_tier_stats,
};
use s3lite_time::Timestamp;
use std::collections::HashMap;

codec!(data_usage_entry_busy, DataUsageEntry, busy_entry());

codec!(data_usage_cache_busy, DataUsageCache, {
    let mut cache = DataUsageCache { info: full_cache().info, ..Default::default() };
    cache.replace("bucket", "", busy_entry());
    cache
});

codec!(tier_stats_busy, TierStats, TierStats { total_size: 1 << 40, num_versions: -3, num_objects: 7 });

codec!(all_tier_stats_busy, AllTierStats, AllTierStats { tiers: tiers("COLD", 1, 2, 3) });
