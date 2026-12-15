//! The data-usage cache the scanner keeps per bucket: entries and their tier statistics, the tree operations (replace,
//! copy, compact, flatten, merge) and the cache file with its older versions.
use crate::usage_cache_tests::legacy_entry::busy_entry;

mod entry_its;
mod that_cache;
mod cache_file;
mod legacy_entry;

use entry_its::tiers;
use that_cache::full_cache;

use crate::codec_check_tests::codec;
use s3lite_types::reloc::usage_cache::{AllTierStats, DataUsageCache, DataUsageEntry, TierStats};

codec!(data_usage_entry_busy, DataUsageEntry, busy_entry());

codec!(data_usage_cache_busy, DataUsageCache, {
    let mut cache = DataUsageCache { info: full_cache().info, ..Default::default() };
    cache.replace("bucket", "", busy_entry());
    cache
});

codec!(tier_stats_busy, TierStats, TierStats { total_size: 1 << 40, num_versions: -3, num_objects: 7 });

codec!(all_tier_stats_busy, AllTierStats, AllTierStats { tiers: tiers("COLD", 1, 2, 3) });
