//! PORT OF go-src/cmd/data-usage-cache_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. The field readers go through the small helpers right below the imports.
#![warn(unused_must_use)]

use crate::reloc::usage_cache::DataUsageCacheV2;
use crate::reloc::usage_cache::DataUsageCacheV3;
use crate::reloc::usage_cache::DataUsageCacheV4;
use crate::reloc::usage_cache::DataUsageCacheV5;
use crate::reloc::usage_cache::DataUsageCacheV6;
use crate::reloc::usage_cache::DataUsageCacheV7;
use crate::reloc::usage_cache::DataUsageEntryV2;
use crate::reloc::usage_cache::DataUsageEntryV3;
use crate::reloc::usage_cache::DataUsageEntryV4;
use crate::reloc::usage_cache::DataUsageEntryV5;
use crate::reloc::usage_cache::DataUsageEntryV6;
use crate::reloc::usage_cache::DataUsageEntryV7;
use crate::reloc::usage_cache::r#gen::read_usage::usage_read_legacy_cache;


macro_rules! usage_cache_legacy {
    ($($cache:ident => $entry:ident),* $(,)?) => {
        $(
            impl $cache {
                pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
                    usage_read_legacy_cache(&mut self.info, &mut self.cache, bytes, $entry::unmarshal_msg)
                }
            }
        )*
    };
}

mod read_usage;
mod all_tier_stats;
mod current_scanner_cycle_impls;
mod data_usage_cache_impls;
mod data_usage_cache_info_impls;
mod data_usage_entry_impls;
mod size_histogram_impls;
mod size_histogram_v1_impls;
mod tier_stats;
mod versions_histogram_impls;
mod data_usage_entry_v2_impls;
mod data_usage_entry_v3_impls;
mod data_usage_entry_v4_impls;
mod data_usage_entry_v5_impls;
mod data_usage_entry_v6_impls;
mod data_usage_entry_v7_impls;

use read_usage::{read_children, read_string_map, read_uint64_array, usage_read_children, usage_tuple_header};

use crate::prelude::{Error, Result};
use crate::reloc::usage_cache::msgp;
use std::collections::HashMap;
use crate::reloc::msgp_read::{read_field, read_map_fields};

usage_cache_legacy!(
    DataUsageCacheV2 => DataUsageEntryV2,
    DataUsageCacheV3 => DataUsageEntryV3,
    DataUsageCacheV4 => DataUsageEntryV4,
    DataUsageCacheV5 => DataUsageEntryV5,
    DataUsageCacheV6 => DataUsageEntryV6,
    DataUsageCacheV7 => DataUsageEntryV7,
);
