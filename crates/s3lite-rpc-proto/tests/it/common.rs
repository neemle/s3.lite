//! Helpers of the scanner message tests: hex codecs and the real nested payloads (`dataUsageCache`, `dataUsageEntry`).
use s3lite_types::reloc::usage_cache::{dataUsageCache, dataUsageEntry};

/// A cache that is told apart from another by its bucket name.
pub fn cache(name: &str) -> dataUsageCache {
    let mut c = dataUsageCache::default();
    c.Info.Name = name.to_string();
    c
}

/// An entry that is told apart from another by its object count.
pub fn entry(objects: u64) -> dataUsageEntry {
    dataUsageEntry { Objects: objects, ..Default::default() }
}

/// The msgp bytes of a nested cache, as the real codec writes them.
pub fn cache_hex(c: &dataUsageCache) -> String {
    hex(&c.MarshalMsg(Vec::new()).unwrap())
}

/// The msgp bytes of a nested entry, as the real codec writes them.
pub fn entry_hex(e: &dataUsageEntry) -> String {
    hex(&e.MarshalMsg(Vec::new()).unwrap())
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}
