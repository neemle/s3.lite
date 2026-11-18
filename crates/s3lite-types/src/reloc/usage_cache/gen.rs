//! PORT OF go-src/cmd/data-usage-cache_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. The field readers go through the small helpers right below the imports.
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::reloc::msgp_read::{read_field, read_map_fields};

// Decoding helpers shared by the UnmarshalMsg bodies below.

/// Reads a `map[string]V` into `map` (replacing its content); `read_val` decodes one value.
fn read_string_map<'a, V: Default>(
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
fn read_children<'a>(children: &mut DataUsageHashMap, bytes: &'a [u8]) -> Result<&'a [u8]> {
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
fn read_uint64_array<'a>(arr: &mut [u64], bytes: &'a [u8], name: &str) -> Result<&'a [u8]> {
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

impl AllTierStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut remaining = bytes;
        remaining = msgp::append_map_header(remaining, 1);
        remaining = msgp::append_string(remaining, "ts");
        remaining = msgp::append_map_header(remaining, z.tiers.len() as u32);
        for (zv1, zv2) in z.tiers.iter() {
            remaining = msgp::append_string(remaining, zv1);
            remaining = msgp::wrap(zv2.marshal_msg(remaining), &[])?;
        }
        Ok(remaining)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        read_map_fields(bytes, |field, bytes| match field {
            "ts" => read_string_map(&mut z.tiers, bytes, "Tiers", TierStats::unmarshal_msg),
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        })
    }
}

impl CurrentScannerCycle {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut remaining = bytes;
        remaining = msgp::append_map_header(remaining, 4);
        remaining = msgp::append_string(remaining, "current");
        remaining = msgp::append_uint64(remaining, (*(&z.current)) as u64);
        remaining = msgp::append_string(remaining, "next");
        remaining = msgp::append_uint64(remaining, (*(&z.next)) as u64);
        remaining = msgp::append_string(remaining, "started");
        remaining = msgp::append_go_time(remaining, (*(&z.started)).clone());
        remaining = msgp::append_string(remaining, "cycleCompleted");
        remaining = msgp::append_array_header(remaining, z.cycle_completed.len() as u32);
        for zv1 in z.cycle_completed.iter() {
            remaining = msgp::append_go_time(remaining, (*zv1).clone());
        }
        Ok(remaining)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        read_map_fields(bytes, |field, bytes| match field {
            "current" => read_field(bytes, &["current"], msgp::read_uint64_bytes, |value| z.current = value as _),
            "next" => read_field(bytes, &["next"], msgp::read_uint64_bytes, |value| z.next = value as _),
            "started" => read_field(bytes, &["started"], msgp::read_go_time_bytes, |value| z.started = value),
            "cycleCompleted" => z.read_cycle_completed(bytes),
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        })
    }

    fn read_cycle_completed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (n, mut bytes) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["cycleCompleted"])?;
        let mut zv3 = std::mem::take(&mut self.cycle_completed);
        zv3.clear();
        for zv4 in 0..n {
            let (value, rest) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["cycleCompleted", &zv4.to_string()])?;
            bytes = rest;
            zv3.push(value);
        }
        self.cycle_completed = zv3;
        Ok(bytes)
    }
}

impl DataUsageCache {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut remaining = bytes;
        remaining = msgp::append_map_header(remaining, 2);
        remaining = msgp::append_string(remaining, "Info");
        remaining = msgp::wrap(z.info.marshal_msg(remaining), &[])?;
        remaining = msgp::append_string(remaining, "Cache");
        remaining = msgp::append_map_header(remaining, z.cache.len() as u32);
        for (zv1, zv2) in z.cache.iter() {
            remaining = msgp::append_string(remaining, zv1);
            remaining = msgp::wrap(zv2.marshal_msg(remaining), &[])?;
        }
        Ok(remaining)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        read_map_fields(bytes, |field, bytes| match field {
            "Info" => msgp::wrap(z.info.unmarshal_msg(bytes), &["Info"]),
            "Cache" => read_string_map(&mut z.cache, bytes, "Cache", DataUsageEntry::unmarshal_msg),
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        })
    }
}

impl DataUsageCacheInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut remaining = bytes;
        remaining = msgp::append_map_header(remaining, 4);
        remaining = msgp::append_string(remaining, "Name");
        remaining = msgp::append_string(remaining, &z.name);
        remaining = msgp::append_string(remaining, "NextCycle");
        remaining = msgp::append_uint32(remaining, (*(&z.next_cycle)) as u32);
        remaining = msgp::append_string(remaining, "LastUpdate");
        remaining = msgp::append_go_time(remaining, (*(&z.last_update)).clone());
        remaining = msgp::append_string(remaining, "SkipHealing");
        remaining = msgp::append_bool(remaining, *(&z.skip_healing));
        Ok(remaining)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        read_map_fields(bytes, |field, bytes| match field {
            "Name" => read_field(bytes, &["Name"], msgp::read_string_bytes, |value| z.name = value.into()),
            "NextCycle" => read_field(bytes, &["NextCycle"], msgp::read_uint32_bytes, |value| z.next_cycle = value as _),
            "LastUpdate" => read_field(bytes, &["LastUpdate"], msgp::read_go_time_bytes, |value| z.last_update = value),
            "SkipHealing" => read_field(bytes, &["SkipHealing"], msgp::read_bool_bytes, |value| z.skip_healing = value),
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        })
    }
}

impl DataUsageEntry {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut remaining = bytes;
        let mut zb0001_len: u32 = 9;
        let omit_all_tier_stats = z.all_tier_stats.is_none();
        if omit_all_tier_stats {
            zb0001_len -= 1;
        }
        remaining = msgp::append_map_header(remaining, zb0001_len);
        remaining = z.marshal_counters(remaining)?;
        if !omit_all_tier_stats {
            remaining = msgp::append_string(remaining, "ats");
            remaining = match z.all_tier_stats.as_ref() {
                None => msgp::append_nil(remaining),
                Some(zv2) => msgp::wrap(zv2.marshal_msg(remaining), &[])?,
            };
        }
        remaining = msgp::append_string(remaining, "c");
        remaining = msgp::append_bool(remaining, *(&z.compacted));
        Ok(remaining)
    }

    /// The map entries "ch" .. "vh" (everything in front of the optional "ats").
    fn marshal_counters(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut remaining = bytes;
        remaining = msgp::append_string(remaining, "ch");
        remaining = msgp::append_array_header(remaining, z.children.len() as u32);
        for zv1 in z.children.iter() {
            remaining = msgp::append_string(remaining, zv1);
        }
        remaining = msgp::append_string(remaining, "sz");
        remaining = msgp::append_int64(remaining, (*(&z.size)) as i64);
        remaining = msgp::append_string(remaining, "os");
        remaining = msgp::append_uint64(remaining, (*(&z.objects)) as u64);
        remaining = msgp::append_string(remaining, "vs");
        remaining = msgp::append_uint64(remaining, (*(&z.versions)) as u64);
        remaining = msgp::append_string(remaining, "dms");
        remaining = msgp::append_uint64(remaining, (*(&z.delete_markers)) as u64);
        remaining = msgp::append_string(remaining, "szs");
        remaining = msgp::wrap(z.obj_sizes.marshal_msg(remaining), &[])?;
        remaining = msgp::append_string(remaining, "vh");
        remaining = msgp::wrap(z.obj_versions.marshal_msg(remaining), &[])?;
        Ok(remaining)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let mut seen_all_tier_stats = false;
        let bytes = read_map_fields(bytes, |field, bytes| match field {
            "ch" => read_children(&mut z.children, bytes),
            "sz" => read_field(bytes, &["Size"], msgp::read_int64_bytes, |value| z.size = value as _),
            "os" => read_field(bytes, &["Objects"], msgp::read_uint64_bytes, |value| z.objects = value as _),
            "vs" => read_field(bytes, &["Versions"], msgp::read_uint64_bytes, |version| z.versions = version as _),
            "dms" => read_field(bytes, &["DeleteMarkers"], msgp::read_uint64_bytes, |value| z.delete_markers = value as _),
            "szs" => msgp::wrap(z.obj_sizes.unmarshal_msg(bytes), &["ObjSizes"]),
            "vh" => msgp::wrap(z.obj_versions.unmarshal_msg(bytes), &["ObjVersions"]),
            "ats" => {
                seen_all_tier_stats = true;
                z.read_all_tier_stats(bytes)
            }
            "c" => read_field(bytes, &["Compacted"], msgp::read_bool_bytes, |value| z.compacted = value),
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        })?;
        // Clear omitted fields.
        if !seen_all_tier_stats {
            z.all_tier_stats = Default::default();
        }
        Ok(bytes)
    }

    fn read_all_tier_stats<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        if msgp::is_nil(bytes) {
            let rest = msgp::read_nil_bytes(bytes)?;
            self.all_tier_stats = None;
            return Ok(rest);
        }
        let mut zv4 = msgp::opt_box_default(&self.all_tier_stats);
        let rest = msgp::wrap(zv4.unmarshal_msg(bytes), &["AllTierStats"])?;
        self.all_tier_stats = Some(Box::new(zv4));
        Ok(rest)
    }
}

impl DataUsageHash {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut remaining = bytes;
        remaining = msgp::append_string(remaining, &self.0);
        Ok(remaining)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut bytes = bytes;
        let (value, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["dataUsageHash"])?;
        self.0 = value.into();
        bytes = rest;
        Ok(bytes)
    }
}

impl SizeHistogram {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut remaining = bytes;
        remaining = msgp::append_array_header(remaining, self.0.len() as u32);
        for zv5 in self.0.iter() {
            remaining = msgp::append_uint64(remaining, (*zv5) as u64);
        }
        Ok(remaining)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        read_uint64_array(&mut self.0, bytes, "sizeHistogram")
    }
}

impl SizeHistogramV1 {

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        read_uint64_array(&mut self.0, bytes, "sizeHistogramV1")
    }
}

impl TierStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut remaining = bytes;
        remaining = msgp::append_map_header(remaining, 3);
        remaining = msgp::append_string(remaining, "ts");
        remaining = msgp::append_uint64(remaining, (*(&z.total_size)) as u64);
        remaining = msgp::append_string(remaining, "nv");
        remaining = msgp::append_int(remaining, (*(&z.num_versions)) as i64);
        remaining = msgp::append_string(remaining, "no");
        remaining = msgp::append_int(remaining, (*(&z.num_objects)) as i64);
        Ok(remaining)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        read_map_fields(bytes, |field, bytes| match field {
            "ts" => read_field(bytes, &["TotalSize"], msgp::read_uint64_bytes, |value| z.total_size = value as _),
            "nv" => read_field(bytes, &["NumVersions"], msgp::read_int_bytes, |version| z.num_versions = version as _),
            "no" => read_field(bytes, &["NumObjects"], msgp::read_int_bytes, |value| z.num_objects = value as _),
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        })
    }
}

impl VersionsHistogram {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut remaining = bytes;
        remaining = msgp::append_array_header(remaining, self.0.len() as u32);
        for zv1 in self.0.iter() {
            remaining = msgp::append_uint64(remaining, (*zv1) as u64);
        }
        Ok(remaining)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        read_uint64_array(&mut self.0, bytes, "versionsHistogram")
    }
}


// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): dataUsageEntryV2 .. dataUsageEntryV7 and dataUsageCacheV2 .. dataUsageCacheV7. Go generates only the
// decoders for these legacy types (`msgp:encode ignore`, `msgp:marshal ignore`), used by dataUsageCache.deserialize
// to migrate caches written by older servers. V2..V6 entries are tuples (arrays), V7 is a map with short keys.

/// dataUsageHashMap.UnmarshalMsg: a map[string]struct{} that Go writes as an array of its keys.
fn usage_read_children(bytes: &[u8]) -> Result<(DataUsageHashMap, &[u8])> {
    let (n, mut bytes) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Children"])?;
    let mut data_usage_hash_map = DataUsageHashMap::new();
    for _ in 0..n {
        let (k, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["Children"])?;
        data_usage_hash_map.insert(k);
        bytes = rest;
    }
    Ok((data_usage_hash_map, bytes))
}

fn usage_tuple_header(bytes: &[u8], want: u32) -> Result<&[u8]> {
    let (n, bytes) = msgp::wrap(msgp::read_array_header_bytes(bytes), &[])?;
    if n != want {
        return Err(Error::new(msgp::ArrayError { wanted: want, got: n }));
    }
    Ok(bytes)
}

impl DataUsageEntryV2 {
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let mut bytes = usage_tuple_header(bytes, 4)?;
        (z.size, bytes) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Size"])?;
        (z.objects, bytes) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["Objects"])?;
        bytes = msgp::wrap(z.obj_sizes.unmarshal_msg(bytes), &["ObjSizes"])?;
        (z.children, bytes) = usage_read_children(bytes)?;
        Ok(bytes)
    }
}

impl DataUsageEntryV3 {
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let mut bytes = usage_tuple_header(bytes, 4)?;
        (z.size, bytes) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Size"])?;
        (z.objects, bytes) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["Objects"])?;
        bytes = msgp::wrap(z.obj_sizes.unmarshal_msg(bytes), &["ObjSizes"])?;
        (z.children, bytes) = usage_read_children(bytes)?;
        Ok(bytes)
    }
}

impl DataUsageEntryV4 {
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let mut bytes = usage_tuple_header(bytes, 4)?;
        (z.children, bytes) = usage_read_children(bytes)?;
        (z.size, bytes) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Size"])?;
        (z.objects, bytes) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["Objects"])?;
        bytes = msgp::wrap(z.obj_sizes.unmarshal_msg(bytes), &["ObjSizes"])?;
        Ok(bytes)
    }
}

impl DataUsageEntryV5 {
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let mut bytes = usage_tuple_header(bytes, 6)?;
        (z.children, bytes) = usage_read_children(bytes)?;
        (z.size, bytes) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Size"])?;
        (z.objects, bytes) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["Objects"])?;
        (z.versions, bytes) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["Versions"])?;
        bytes = msgp::wrap(z.obj_sizes.unmarshal_msg(bytes), &["ObjSizes"])?;
        (z.compacted, bytes) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Compacted"])?;
        Ok(bytes)
    }
}

impl DataUsageEntryV6 {
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let mut bytes = usage_tuple_header(bytes, 6)?;
        (z.children, bytes) = usage_read_children(bytes)?;
        (z.size, bytes) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Size"])?;
        (z.objects, bytes) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["Objects"])?;
        (z.versions, bytes) = msgp::wrap(msgp::read_uint64_bytes(bytes), &["Versions"])?;
        bytes = msgp::wrap(z.obj_sizes.unmarshal_msg(bytes), &["ObjSizes"])?;
        (z.compacted, bytes) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Compacted"])?;
        Ok(bytes)
    }
}

impl DataUsageEntryV7 {
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        // clearomitted: a key that is absent decodes as the zero value (the allTierStats pointer is `omitempty`)
        z.all_tier_stats = None;
        read_map_fields(bytes, |field, bytes| match field {
            "ch" => usage_read_children(bytes).map(|(value, rest)| {
                z.children = value;
                rest
            }),
            "sz" => read_field(bytes, &["Size"], msgp::read_int64_bytes, |value| z.size = value),
            "os" => read_field(bytes, &["Objects"], msgp::read_uint64_bytes, |value| z.objects = value),
            "vs" => read_field(bytes, &["Versions"], msgp::read_uint64_bytes, |version| z.versions = version),
            "dms" => read_field(bytes, &["DeleteMarkers"], msgp::read_uint64_bytes, |value| z.delete_markers = value),
            "szs" => msgp::wrap(z.obj_sizes.unmarshal_msg(bytes), &["ObjSizes"]),
            "vh" => msgp::wrap(z.obj_versions.unmarshal_msg(bytes), &["ObjVersions"]),
            "ats" => z.read_all_tier_stats(bytes),
            "c" => read_field(bytes, &["Compacted"], msgp::read_bool_bytes, |value| z.compacted = value),
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        })
    }

    fn read_all_tier_stats<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        if msgp::is_nil(bytes) {
            let rest = msgp::wrap(msgp::read_nil_bytes(bytes), &["AllTierStats"])?;
            self.all_tier_stats = None;
            return Ok(rest);
        }
        let mut all_tier_stats = AllTierStats::default();
        let rest = msgp::wrap(all_tier_stats.unmarshal_msg(bytes), &["AllTierStats"])?;
        self.all_tier_stats = Some(Box::new(all_tier_stats));
        Ok(rest)
    }
}

/// The `Info` / `Cache` map of a legacy cache file; `read_entry` decodes one entry of the cache's version.
fn usage_read_legacy_cache<'a, E: Default>(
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

usage_cache_legacy!(
    DataUsageCacheV2 => DataUsageEntryV2,
    DataUsageCacheV3 => DataUsageEntryV3,
    DataUsageCacheV4 => DataUsageEntryV4,
    DataUsageCacheV5 => DataUsageEntryV5,
    DataUsageCacheV6 => DataUsageEntryV6,
    DataUsageCacheV7 => DataUsageEntryV7,
);
