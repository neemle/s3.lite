//! Helpers of the scanner message tests: hex codecs and the real nested payloads (`dataUsageCache`, `dataUsageEntry`).
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry};

/// A cache that is told apart from another by its bucket name.
pub fn cache(name: &str) -> DataUsageCache {
    let mut data_usage_cache = DataUsageCache::default();
    data_usage_cache.info.name = name.to_string();
    data_usage_cache
}

/// An entry that is told apart from another by its object count.
pub fn entry(objects: u64) -> DataUsageEntry {
    DataUsageEntry { objects: objects, ..Default::default() }
}

/// The msgp bytes of a nested cache, as the real codec writes them.
pub fn cache_hex(data_usage_cache: &DataUsageCache) -> String {
    hex(&data_usage_cache.marshal_msg(Vec::new()))
}

/// The msgp bytes of a nested entry, as the real codec writes them.
pub fn entry_hex(data_usage_entry: &DataUsageEntry) -> String {
    hex(&data_usage_entry.marshal_msg(Vec::new()))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
}
