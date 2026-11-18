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
        let (key, r) = msgp::wrap(msgp::read_string_bytes(bytes), &[name])?;
        let mut value = V::default();
        bytes = msgp::wrap(read_val(&mut value, r), &[name])?;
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
        let (k, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Children"])?;
        fresh.insert(k);
        bytes = r;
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
        let (v, r) = msgp::wrap(msgp::read_uint64_bytes(bytes), &[name, &i.to_string()])?;
        arr[i as usize] = v;
        bytes = r;
    }
    Ok(bytes)
}

impl AllTierStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 1);
        o = msgp::append_string(o, "ts");
        o = msgp::append_map_header(o, z.tiers.len() as u32);
        for (zv1, zv2) in z.tiers.iter() {
            o = msgp::append_string(o, zv1);
            o = msgp::wrap(zv2.marshal_msg(o), &[])?;
        }
        Ok(o)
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
        let mut o = bytes;
        o = msgp::append_map_header(o, 4);
        o = msgp::append_string(o, "current");
        o = msgp::append_uint64(o, (*(&z.current)) as u64);
        o = msgp::append_string(o, "next");
        o = msgp::append_uint64(o, (*(&z.next)) as u64);
        o = msgp::append_string(o, "started");
        o = msgp::append_go_time(o, (*(&z.started)).clone());
        o = msgp::append_string(o, "cycleCompleted");
        o = msgp::append_array_header(o, z.cycle_completed.len() as u32);
        for zv1 in z.cycle_completed.iter() {
            o = msgp::append_go_time(o, (*zv1).clone());
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        read_map_fields(bytes, |field, bytes| match field {
            "current" => read_field(bytes, &["current"], msgp::read_uint64_bytes, |v| z.current = v as _),
            "next" => read_field(bytes, &["next"], msgp::read_uint64_bytes, |v| z.next = v as _),
            "started" => read_field(bytes, &["started"], msgp::read_go_time_bytes, |v| z.started = v),
            "cycleCompleted" => z.read_cycle_completed(bytes),
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        })
    }

    fn read_cycle_completed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (n, mut bytes) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["cycleCompleted"])?;
        let mut zv3 = std::mem::take(&mut self.cycle_completed);
        zv3.clear();
        for zv4 in 0..n {
            let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["cycleCompleted", &zv4.to_string()])?;
            bytes = r;
            zv3.push(v);
        }
        self.cycle_completed = zv3;
        Ok(bytes)
    }
}

impl DataUsageCache {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "Info");
        o = msgp::wrap(z.info.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "Cache");
        o = msgp::append_map_header(o, z.cache.len() as u32);
        for (zv1, zv2) in z.cache.iter() {
            o = msgp::append_string(o, zv1);
            o = msgp::wrap(zv2.marshal_msg(o), &[])?;
        }
        Ok(o)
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
        let mut o = bytes;
        o = msgp::append_map_header(o, 4);
        o = msgp::append_string(o, "Name");
        o = msgp::append_string(o, &z.name);
        o = msgp::append_string(o, "NextCycle");
        o = msgp::append_uint32(o, (*(&z.next_cycle)) as u32);
        o = msgp::append_string(o, "LastUpdate");
        o = msgp::append_go_time(o, (*(&z.last_update)).clone());
        o = msgp::append_string(o, "SkipHealing");
        o = msgp::append_bool(o, *(&z.skip_healing));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        read_map_fields(bytes, |field, bytes| match field {
            "Name" => read_field(bytes, &["Name"], msgp::read_string_bytes, |v| z.name = v.into()),
            "NextCycle" => read_field(bytes, &["NextCycle"], msgp::read_uint32_bytes, |v| z.next_cycle = v as _),
            "LastUpdate" => read_field(bytes, &["LastUpdate"], msgp::read_go_time_bytes, |v| z.last_update = v),
            "SkipHealing" => read_field(bytes, &["SkipHealing"], msgp::read_bool_bytes, |v| z.skip_healing = v),
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        })
    }
}

impl DataUsageEntry {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        let mut zb0001_len: u32 = 9;
        let omit_all_tier_stats = z.all_tier_stats.is_none();
        if omit_all_tier_stats {
            zb0001_len -= 1;
        }
        o = msgp::append_map_header(o, zb0001_len);
        o = z.marshal_counters(o)?;
        if !omit_all_tier_stats {
            o = msgp::append_string(o, "ats");
            o = match z.all_tier_stats.as_ref() {
                None => msgp::append_nil(o),
                Some(zv2) => msgp::wrap(zv2.marshal_msg(o), &[])?,
            };
        }
        o = msgp::append_string(o, "c");
        o = msgp::append_bool(o, *(&z.compacted));
        Ok(o)
    }

    /// The map entries "ch" .. "vh" (everything in front of the optional "ats").
    fn marshal_counters(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_string(o, "ch");
        o = msgp::append_array_header(o, z.children.len() as u32);
        for zv1 in z.children.iter() {
            o = msgp::append_string(o, zv1);
        }
        o = msgp::append_string(o, "sz");
        o = msgp::append_int64(o, (*(&z.size)) as i64);
        o = msgp::append_string(o, "os");
        o = msgp::append_uint64(o, (*(&z.objects)) as u64);
        o = msgp::append_string(o, "vs");
        o = msgp::append_uint64(o, (*(&z.versions)) as u64);
        o = msgp::append_string(o, "dms");
        o = msgp::append_uint64(o, (*(&z.delete_markers)) as u64);
        o = msgp::append_string(o, "szs");
        o = msgp::wrap(z.obj_sizes.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "vh");
        o = msgp::wrap(z.obj_versions.marshal_msg(o), &[])?;
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let mut seen_all_tier_stats = false;
        let bytes = read_map_fields(bytes, |field, bytes| match field {
            "ch" => read_children(&mut z.children, bytes),
            "sz" => read_field(bytes, &["Size"], msgp::read_int64_bytes, |v| z.size = v as _),
            "os" => read_field(bytes, &["Objects"], msgp::read_uint64_bytes, |v| z.objects = v as _),
            "vs" => read_field(bytes, &["Versions"], msgp::read_uint64_bytes, |v| z.versions = v as _),
            "dms" => read_field(bytes, &["DeleteMarkers"], msgp::read_uint64_bytes, |v| z.delete_markers = v as _),
            "szs" => msgp::wrap(z.obj_sizes.unmarshal_msg(bytes), &["ObjSizes"]),
            "vh" => msgp::wrap(z.obj_versions.unmarshal_msg(bytes), &["ObjVersions"]),
            "ats" => {
                seen_all_tier_stats = true;
                z.read_all_tier_stats(bytes)
            }
            "c" => read_field(bytes, &["Compacted"], msgp::read_bool_bytes, |v| z.compacted = v),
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
        let mut o = bytes;
        o = msgp::append_string(o, &self.0);
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut bytes = bytes;
        let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["dataUsageHash"])?;
        self.0 = v.into();
        bytes = r;
        Ok(bytes)
    }
}

impl SizeHistogram {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = bytes;
        o = msgp::append_array_header(o, self.0.len() as u32);
        for zv5 in self.0.iter() {
            o = msgp::append_uint64(o, (*zv5) as u64);
        }
        Ok(o)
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
        let mut o = bytes;
        o = msgp::append_map_header(o, 3);
        o = msgp::append_string(o, "ts");
        o = msgp::append_uint64(o, (*(&z.total_size)) as u64);
        o = msgp::append_string(o, "nv");
        o = msgp::append_int(o, (*(&z.num_versions)) as i64);
        o = msgp::append_string(o, "no");
        o = msgp::append_int(o, (*(&z.num_objects)) as i64);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        read_map_fields(bytes, |field, bytes| match field {
            "ts" => read_field(bytes, &["TotalSize"], msgp::read_uint64_bytes, |v| z.total_size = v as _),
            "nv" => read_field(bytes, &["NumVersions"], msgp::read_int_bytes, |v| z.num_versions = v as _),
            "no" => read_field(bytes, &["NumObjects"], msgp::read_int_bytes, |v| z.num_objects = v as _),
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        })
    }
}

impl VersionsHistogram {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = bytes;
        o = msgp::append_array_header(o, self.0.len() as u32);
        for zv1 in self.0.iter() {
            o = msgp::append_uint64(o, (*zv1) as u64);
        }
        Ok(o)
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
    let mut m = DataUsageHashMap::new();
    for _ in 0..n {
        let (k, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Children"])?;
        m.insert(k);
        bytes = r;
    }
    Ok((m, bytes))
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
            "ch" => usage_read_children(bytes).map(|(v, r)| {
                z.children = v;
                r
            }),
            "sz" => read_field(bytes, &["Size"], msgp::read_int64_bytes, |v| z.size = v),
            "os" => read_field(bytes, &["Objects"], msgp::read_uint64_bytes, |v| z.objects = v),
            "vs" => read_field(bytes, &["Versions"], msgp::read_uint64_bytes, |v| z.versions = v),
            "dms" => read_field(bytes, &["DeleteMarkers"], msgp::read_uint64_bytes, |v| z.delete_markers = v),
            "szs" => msgp::wrap(z.obj_sizes.unmarshal_msg(bytes), &["ObjSizes"]),
            "vh" => msgp::wrap(z.obj_versions.unmarshal_msg(bytes), &["ObjVersions"]),
            "ats" => z.read_all_tier_stats(bytes),
            "c" => read_field(bytes, &["Compacted"], msgp::read_bool_bytes, |v| z.compacted = v),
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        })
    }

    fn read_all_tier_stats<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        if msgp::is_nil(bytes) {
            let rest = msgp::wrap(msgp::read_nil_bytes(bytes), &["AllTierStats"])?;
            self.all_tier_stats = None;
            return Ok(rest);
        }
        let mut a = AllTierStats::default();
        let rest = msgp::wrap(a.unmarshal_msg(bytes), &["AllTierStats"])?;
        self.all_tier_stats = Some(Box::new(a));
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
    let (mut m, mut r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["Cache"])?;
    cache.clear();
    while m > 0 {
        m -= 1;
        let (k, r2) = msgp::wrap(msgp::read_string_bytes(r), &["Cache"])?;
        let mut e = E::default();
        r = msgp::wrap(read_entry(&mut e, r2), &["Cache", &k])?;
        cache.insert(k, e);
    }
    Ok(r)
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
