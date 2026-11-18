//! Helpers of the scanner message tests: hex codecs and the real nested payloads (`dataUsageCache`, `dataUsageEntry`).
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry};

/// A cache that is told apart from another by its bucket name.
pub fn cache(name: &str) -> DataUsageCache {
    let mut c = DataUsageCache::default();
    c.info.name = name.to_string();
    c
}

/// An entry that is told apart from another by its object count.
pub fn entry(objects: u64) -> DataUsageEntry {
    DataUsageEntry { objects: objects, ..Default::default() }
}

/// The msgp bytes of a nested cache, as the real codec writes them.
pub fn cache_hex(c: &DataUsageCache) -> String {
    hex(&c.marshal_msg(Vec::new()).unwrap())
}

/// The msgp bytes of a nested entry, as the real codec writes them.
pub fn entry_hex(e: &DataUsageEntry) -> String {
    hex(&e.marshal_msg(Vec::new()).unwrap())
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
}
