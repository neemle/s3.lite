use crate::reloc::usage_cache::DataUsageCacheInfo;
use crate::reloc::usage_cache::DataUsageHashMap;
use crate::prelude::{Error, Result};
use crate::reloc::usage_cache::msgp;
use std::collections::HashMap;
use crate::reloc::msgp_read::read_map_fields;

// Decoding helpers shared by the UnmarshalMsg bodies below.

/// Reads a `map[string]V` into `map` (replacing its content); `read_val` decodes one value.
pub(super) fn read_string_map<'a, V: Default>(
    map: &mut HashMap<String, V>,
    bytes: &'a [u8],
    name: &str,
    read_val: impl Fn(&mut V, &'a [u8]) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    let (n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[name])?;
    let mut fresh = std::mem::take(map);
    fresh.clear();
    for _ in 0..n {
        let (key, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &[name])?;
        let mut value = V::default();
        bytes = msgp::wrap(read_val(&mut value, rest), &[name])?;
        fresh.insert(key, value);
    }
    *map = fresh;
    Ok(bytes)
}

/// Reads the "ch" array of strings into `children` (replacing its content).
pub(super) fn read_children<'a>(children: &mut DataUsageHashMap, bytes: &'a [u8]) -> Result<&'a [u8]> {
    let (n, mut bytes) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Children"])?;
    let mut fresh = std::mem::take(children);
    fresh.clear();
    for _ in 0..n {
        let (k, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["Children"])?;
        fresh.insert(k);
        bytes = rest;
    }
    *children = fresh;
    Ok(bytes)
}

/// Reads a fixed-size array of uint64 (the histograms); a different length on the wire is an error.
pub(super) fn read_uint64_array<'a>(arr: &mut [u64], bytes: &'a [u8], name: &str) -> Result<&'a [u8]> {
    let (n, mut bytes) = msgp::wrap(msgp::read_array_header_bytes(bytes), &[name])?;
    if n as usize != arr.len() {
        return Err(Error::new(msgp::ArrayError { wanted: arr.len() as u32, got: n }));
    }
    for i in 0..n {
        let (value, rest) = msgp::wrap(msgp::read_uint64_bytes(bytes), &[name, &i.to_string()])?;
        arr[i as usize] = value;
        bytes = rest;
    }
    Ok(bytes)
}

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the reference) =====

// PORTED(msgp): dataUsageEntryV2 .. dataUsageEntryV7 and dataUsageCacheV2 .. dataUsageCacheV7. The reference
// generates only the decoders for these legacy types (`msgp:encode ignore`, `msgp:marshal ignore`), used by
// dataUsageCache.deserialize to migrate caches written by older servers. V2..V6 entries are tuples (arrays), V7 is a
// map with short keys.

/// dataUsageHashMap.UnmarshalMsg: a map[string]struct{} that the reference writes as an array of
/// its keys.
pub(super) fn usage_read_children(bytes: &[u8]) -> Result<(DataUsageHashMap, &[u8])> {
    let (n, mut bytes) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Children"])?;
    let mut data_usage_hash_map = DataUsageHashMap::new();
    for _ in 0..n {
        let (k, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["Children"])?;
        data_usage_hash_map.insert(k);
        bytes = rest;
    }
    Ok((data_usage_hash_map, bytes))
}

pub(super) fn usage_tuple_header(bytes: &[u8], want: u32) -> Result<&[u8]> {
    let (n, bytes) = msgp::wrap(msgp::read_array_header_bytes(bytes), &[])?;
    if n != want {
        return Err(Error::new(msgp::ArrayError { wanted: want, got: n }));
    }
    Ok(bytes)
}

/// The `Info` / `Cache` map of a legacy cache file; `read_entry` decodes one entry of the cache's version.
pub(crate) fn usage_read_legacy_cache<'a, E: Default>(
    info: &mut DataUsageCacheInfo,
    cache: &mut HashMap<String, E>,
    bytes: &'a [u8],
    read_entry: impl Fn(&mut E, &'a [u8]) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    read_map_fields(bytes, |field, bytes| match field {
        "Info" => msgp::wrap(info.unmarshal_msg(bytes), &["Info"]),
        "Cache" => usage_read_legacy_entries(cache, bytes, &read_entry),
        _ => msgp::wrap(msgp::skip(bytes), &[]),
    })
}

fn usage_read_legacy_entries<'a, E: Default>(
    cache: &mut HashMap<String, E>,
    bytes: &'a [u8],
    read_entry: &impl Fn(&mut E, &'a [u8]) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    let (mut map, mut rest) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["Cache"])?;
    cache.clear();
    while map > 0 {
        map -= 1;
        let (k, r2) = msgp::wrap(msgp::read_string_bytes(rest), &["Cache"])?;
        let mut entry = E::default();
        rest = msgp::wrap(read_entry(&mut entry, r2), &["Cache", &k])?;
        cache.insert(k, entry);
    }
    Ok(rest)
}
