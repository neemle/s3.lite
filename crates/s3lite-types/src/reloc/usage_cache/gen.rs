//! PORT OF go-src/cmd/data-usage-cache_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. The field readers go through the small helpers right below the imports.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::reloc::msgp_read::{readField, readMapFields};

// Decoding helpers shared by the UnmarshalMsg bodies below.

/// Reads a `map[string]V` into `map` (replacing its content); `read_val` decodes one value.
fn readStringMap<'a, V: Default>(
    map: &mut HashMap<String, V>,
    bts: &'a [u8],
    name: &str,
    read_val: impl Fn(&mut V, &'a [u8]) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    let (n, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[name])?;
    let mut fresh = std::mem::take(map);
    fresh.clear();
    for _ in 0..n {
        let (key, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &[name])?;
        let mut val = V::default();
        bts = msgp::Wrap(read_val(&mut val, r), &[name])?;
        fresh.insert(key, val);
    }
    *map = fresh;
    Ok(bts)
}

/// Reads the "ch" array of strings into `children` (replacing its content).
fn readChildren<'a>(children: &mut dataUsageHashMap, bts: &'a [u8]) -> Result<&'a [u8]> {
    let (n, mut bts) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Children"])?;
    let mut fresh = std::mem::take(children);
    fresh.clear();
    for _ in 0..n {
        let (k, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Children"])?;
        fresh.insert(k);
        bts = r;
    }
    *children = fresh;
    Ok(bts)
}

/// Reads a fixed-size array of uint64 (the histograms); a different length on the wire is an error.
fn readUint64Array<'a>(arr: &mut [u64], bts: &'a [u8], name: &str) -> Result<&'a [u8]> {
    let (n, mut bts) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &[name])?;
    if n as usize != arr.len() {
        return Err(Error::new(msgp::ArrayError { Wanted: arr.len() as u32, Got: n }));
    }
    for i in 0..n {
        let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &[name, &i.to_string()])?;
        arr[i as usize] = v;
        bts = r;
    }
    Ok(bts)
}

impl allTierStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "ts");
        o = msgp::AppendMapHeader(o, z.Tiers.len() as u32);
        for (zv1, zv2) in z.Tiers.iter() {
            o = msgp::AppendString(o, zv1);
            o = msgp::Wrap(zv2.MarshalMsg(o), &[])?;
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        readMapFields(bts, |field, bts| match field {
            "ts" => readStringMap(&mut z.Tiers, bts, "Tiers", tierStats::UnmarshalMsg),
            _ => msgp::Wrap(msgp::Skip(bts), &[]),
        })
    }
}

impl currentScannerCycle {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 4);
        o = msgp::AppendString(o, "current");
        o = msgp::AppendUint64(o, (*(&z.current)) as u64);
        o = msgp::AppendString(o, "next");
        o = msgp::AppendUint64(o, (*(&z.next)) as u64);
        o = msgp::AppendString(o, "started");
        o = msgp::AppendGoTime(o, (*(&z.started)).clone());
        o = msgp::AppendString(o, "cycleCompleted");
        o = msgp::AppendArrayHeader(o, z.cycleCompleted.len() as u32);
        for zv1 in z.cycleCompleted.iter() {
            o = msgp::AppendGoTime(o, (*zv1).clone());
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        readMapFields(bts, |field, bts| match field {
            "current" => readField(bts, &["current"], msgp::ReadUint64Bytes, |v| z.current = v as _),
            "next" => readField(bts, &["next"], msgp::ReadUint64Bytes, |v| z.next = v as _),
            "started" => readField(bts, &["started"], msgp::ReadGoTimeBytes, |v| z.started = v),
            "cycleCompleted" => z.readCycleCompleted(bts),
            _ => msgp::Wrap(msgp::Skip(bts), &[]),
        })
    }

    fn readCycleCompleted<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (n, mut bts) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["cycleCompleted"])?;
        let mut zv3 = std::mem::take(&mut self.cycleCompleted);
        zv3.clear();
        for zv4 in 0..n {
            let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["cycleCompleted", &zv4.to_string()])?;
            bts = r;
            zv3.push(v);
        }
        self.cycleCompleted = zv3;
        Ok(bts)
    }
}

impl dataUsageCache {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "Info");
        o = msgp::Wrap(z.Info.MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "Cache");
        o = msgp::AppendMapHeader(o, z.Cache.len() as u32);
        for (zv1, zv2) in z.Cache.iter() {
            o = msgp::AppendString(o, zv1);
            o = msgp::Wrap(zv2.MarshalMsg(o), &[])?;
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        readMapFields(bts, |field, bts| match field {
            "Info" => msgp::Wrap(z.Info.UnmarshalMsg(bts), &["Info"]),
            "Cache" => readStringMap(&mut z.Cache, bts, "Cache", dataUsageEntry::UnmarshalMsg),
            _ => msgp::Wrap(msgp::Skip(bts), &[]),
        })
    }
}

impl dataUsageCacheInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 4);
        o = msgp::AppendString(o, "Name");
        o = msgp::AppendString(o, (&z.Name));
        o = msgp::AppendString(o, "NextCycle");
        o = msgp::AppendUint32(o, (*(&z.NextCycle)) as u32);
        o = msgp::AppendString(o, "LastUpdate");
        o = msgp::AppendGoTime(o, (*(&z.LastUpdate)).clone());
        o = msgp::AppendString(o, "SkipHealing");
        o = msgp::AppendBool(o, *(&z.SkipHealing));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        readMapFields(bts, |field, bts| match field {
            "Name" => readField(bts, &["Name"], msgp::ReadStringBytes, |v| z.Name = v.into()),
            "NextCycle" => readField(bts, &["NextCycle"], msgp::ReadUint32Bytes, |v| z.NextCycle = v as _),
            "LastUpdate" => readField(bts, &["LastUpdate"], msgp::ReadGoTimeBytes, |v| z.LastUpdate = v),
            "SkipHealing" => readField(bts, &["SkipHealing"], msgp::ReadBoolBytes, |v| z.SkipHealing = v),
            _ => msgp::Wrap(msgp::Skip(bts), &[]),
        })
    }
}

impl dataUsageEntry {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        let mut zb0001Len: u32 = 9;
        let omitAllTierStats = z.AllTierStats.is_none();
        if omitAllTierStats {
            zb0001Len -= 1;
        }
        o = msgp::AppendMapHeader(o, zb0001Len);
        o = z.marshalCounters(o)?;
        if !omitAllTierStats {
            o = msgp::AppendString(o, "ats");
            o = match z.AllTierStats.as_ref() {
                None => msgp::AppendNil(o),
                Some(zv2) => msgp::Wrap(zv2.MarshalMsg(o), &[])?,
            };
        }
        o = msgp::AppendString(o, "c");
        o = msgp::AppendBool(o, *(&z.Compacted));
        Ok(o)
    }

    /// The map entries "ch" .. "vh" (everything in front of the optional "ats").
    fn marshalCounters(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendString(o, "ch");
        o = msgp::AppendArrayHeader(o, z.Children.len() as u32);
        for zv1 in z.Children.iter() {
            o = msgp::AppendString(o, zv1);
        }
        o = msgp::AppendString(o, "sz");
        o = msgp::AppendInt64(o, (*(&z.Size)) as i64);
        o = msgp::AppendString(o, "os");
        o = msgp::AppendUint64(o, (*(&z.Objects)) as u64);
        o = msgp::AppendString(o, "vs");
        o = msgp::AppendUint64(o, (*(&z.Versions)) as u64);
        o = msgp::AppendString(o, "dms");
        o = msgp::AppendUint64(o, (*(&z.DeleteMarkers)) as u64);
        o = msgp::AppendString(o, "szs");
        o = msgp::Wrap(z.ObjSizes.MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "vh");
        o = msgp::Wrap(z.ObjVersions.MarshalMsg(o), &[])?;
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let mut seenAllTierStats = false;
        let bts = readMapFields(bts, |field, bts| match field {
            "ch" => readChildren(&mut z.Children, bts),
            "sz" => readField(bts, &["Size"], msgp::ReadInt64Bytes, |v| z.Size = v as _),
            "os" => readField(bts, &["Objects"], msgp::ReadUint64Bytes, |v| z.Objects = v as _),
            "vs" => readField(bts, &["Versions"], msgp::ReadUint64Bytes, |v| z.Versions = v as _),
            "dms" => readField(bts, &["DeleteMarkers"], msgp::ReadUint64Bytes, |v| z.DeleteMarkers = v as _),
            "szs" => msgp::Wrap(z.ObjSizes.UnmarshalMsg(bts), &["ObjSizes"]),
            "vh" => msgp::Wrap(z.ObjVersions.UnmarshalMsg(bts), &["ObjVersions"]),
            "ats" => {
                seenAllTierStats = true;
                z.readAllTierStats(bts)
            }
            "c" => readField(bts, &["Compacted"], msgp::ReadBoolBytes, |v| z.Compacted = v),
            _ => msgp::Wrap(msgp::Skip(bts), &[]),
        })?;
        // Clear omitted fields.
        if !seenAllTierStats {
            z.AllTierStats = Default::default();
        }
        Ok(bts)
    }

    fn readAllTierStats<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        if msgp::IsNil(bts) {
            let rest = msgp::ReadNilBytes(bts)?;
            self.AllTierStats = None;
            return Ok(rest);
        }
        let mut zv4 = msgp::opt_box_default(&self.AllTierStats);
        let rest = msgp::Wrap(zv4.UnmarshalMsg(bts), &["AllTierStats"])?;
        self.AllTierStats = Some(Box::new(zv4));
        Ok(rest)
    }
}

impl dataUsageHash {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendString(o, (&self.0));
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let mut bts = bts;
        let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["dataUsageHash"])?;
        self.0 = v.into();
        bts = r;
        Ok(bts)
    }
}

impl sizeHistogram {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendArrayHeader(o, self.0.len() as u32);
        for zv5 in self.0.iter() {
            o = msgp::AppendUint64(o, (*zv5) as u64);
        }
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        readUint64Array(&mut self.0, bts, "sizeHistogram")
    }
}

impl sizeHistogramV1 {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendArrayHeader(o, self.0.len() as u32);
        for zv7 in self.0.iter() {
            o = msgp::AppendUint64(o, (*zv7) as u64);
        }
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        readUint64Array(&mut self.0, bts, "sizeHistogramV1")
    }
}

impl tierStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "ts");
        o = msgp::AppendUint64(o, (*(&z.TotalSize)) as u64);
        o = msgp::AppendString(o, "nv");
        o = msgp::AppendInt(o, (*(&z.NumVersions)) as i64);
        o = msgp::AppendString(o, "no");
        o = msgp::AppendInt(o, (*(&z.NumObjects)) as i64);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        readMapFields(bts, |field, bts| match field {
            "ts" => readField(bts, &["TotalSize"], msgp::ReadUint64Bytes, |v| z.TotalSize = v as _),
            "nv" => readField(bts, &["NumVersions"], msgp::ReadIntBytes, |v| z.NumVersions = v as _),
            "no" => readField(bts, &["NumObjects"], msgp::ReadIntBytes, |v| z.NumObjects = v as _),
            _ => msgp::Wrap(msgp::Skip(bts), &[]),
        })
    }
}

impl versionsHistogram {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendArrayHeader(o, self.0.len() as u32);
        for zv1 in self.0.iter() {
            o = msgp::AppendUint64(o, (*zv1) as u64);
        }
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        readUint64Array(&mut self.0, bts, "versionsHistogram")
    }
}


// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): dataUsageEntryV2 .. dataUsageEntryV7 and dataUsageCacheV2 .. dataUsageCacheV7. Go generates only the
// decoders for these legacy types (`msgp:encode ignore`, `msgp:marshal ignore`), used by dataUsageCache.deserialize
// to migrate caches written by older servers. V2..V6 entries are tuples (arrays), V7 is a map with short keys.

/// dataUsageHashMap.UnmarshalMsg: a map[string]struct{} that Go writes as an array of its keys.
fn usageReadChildren(bts: &[u8]) -> Result<(dataUsageHashMap, &[u8])> {
    let (n, mut bts) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Children"])?;
    let mut m = dataUsageHashMap::new();
    for _ in 0..n {
        let (k, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Children"])?;
        m.insert(k);
        bts = r;
    }
    Ok((m, bts))
}

fn usageTupleHeader(bts: &[u8], want: u32) -> Result<&[u8]> {
    let (n, bts) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &[])?;
    if n != want {
        return Err(Error::new(msgp::ArrayError { Wanted: want, Got: n }));
    }
    Ok(bts)
}

impl dataUsageEntryV2 {
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let mut bts = usageTupleHeader(bts, 4)?;
        (z.Size, bts) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Size"])?;
        (z.Objects, bts) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["Objects"])?;
        bts = msgp::Wrap(z.ObjSizes.UnmarshalMsg(bts), &["ObjSizes"])?;
        (z.Children, bts) = usageReadChildren(bts)?;
        Ok(bts)
    }
}

impl dataUsageEntryV3 {
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let mut bts = usageTupleHeader(bts, 4)?;
        (z.Size, bts) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Size"])?;
        (z.Objects, bts) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["Objects"])?;
        bts = msgp::Wrap(z.ObjSizes.UnmarshalMsg(bts), &["ObjSizes"])?;
        (z.Children, bts) = usageReadChildren(bts)?;
        Ok(bts)
    }
}

impl dataUsageEntryV4 {
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let mut bts = usageTupleHeader(bts, 4)?;
        (z.Children, bts) = usageReadChildren(bts)?;
        (z.Size, bts) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Size"])?;
        (z.Objects, bts) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["Objects"])?;
        bts = msgp::Wrap(z.ObjSizes.UnmarshalMsg(bts), &["ObjSizes"])?;
        Ok(bts)
    }
}

impl dataUsageEntryV5 {
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let mut bts = usageTupleHeader(bts, 6)?;
        (z.Children, bts) = usageReadChildren(bts)?;
        (z.Size, bts) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Size"])?;
        (z.Objects, bts) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["Objects"])?;
        (z.Versions, bts) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["Versions"])?;
        bts = msgp::Wrap(z.ObjSizes.UnmarshalMsg(bts), &["ObjSizes"])?;
        (z.Compacted, bts) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Compacted"])?;
        Ok(bts)
    }
}

impl dataUsageEntryV6 {
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let mut bts = usageTupleHeader(bts, 6)?;
        (z.Children, bts) = usageReadChildren(bts)?;
        (z.Size, bts) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Size"])?;
        (z.Objects, bts) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["Objects"])?;
        (z.Versions, bts) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["Versions"])?;
        bts = msgp::Wrap(z.ObjSizes.UnmarshalMsg(bts), &["ObjSizes"])?;
        (z.Compacted, bts) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Compacted"])?;
        Ok(bts)
    }
}

impl dataUsageEntryV7 {
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        // clearomitted: a key that is absent decodes as the zero value (the allTierStats pointer is `omitempty`)
        z.AllTierStats = None;
        readMapFields(bts, |field, bts| match field {
            "ch" => usageReadChildren(bts).map(|(v, r)| {
                z.Children = v;
                r
            }),
            "sz" => readField(bts, &["Size"], msgp::ReadInt64Bytes, |v| z.Size = v),
            "os" => readField(bts, &["Objects"], msgp::ReadUint64Bytes, |v| z.Objects = v),
            "vs" => readField(bts, &["Versions"], msgp::ReadUint64Bytes, |v| z.Versions = v),
            "dms" => readField(bts, &["DeleteMarkers"], msgp::ReadUint64Bytes, |v| z.DeleteMarkers = v),
            "szs" => msgp::Wrap(z.ObjSizes.UnmarshalMsg(bts), &["ObjSizes"]),
            "vh" => msgp::Wrap(z.ObjVersions.UnmarshalMsg(bts), &["ObjVersions"]),
            "ats" => z.readAllTierStats(bts),
            "c" => readField(bts, &["Compacted"], msgp::ReadBoolBytes, |v| z.Compacted = v),
            _ => msgp::Wrap(msgp::Skip(bts), &[]),
        })
    }

    fn readAllTierStats<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        if msgp::IsNil(bts) {
            let rest = msgp::Wrap(msgp::ReadNilBytes(bts), &["AllTierStats"])?;
            self.AllTierStats = None;
            return Ok(rest);
        }
        let mut a = allTierStats::default();
        let rest = msgp::Wrap(a.UnmarshalMsg(bts), &["AllTierStats"])?;
        self.AllTierStats = Some(Box::new(a));
        Ok(rest)
    }
}

/// The `Info` / `Cache` map of a legacy cache file; `read_entry` decodes one entry of the cache's version.
fn usageReadLegacyCache<'a, E: Default>(
    info: &mut dataUsageCacheInfo,
    cache: &mut HashMap<String, E>,
    bts: &'a [u8],
    read_entry: impl Fn(&mut E, &'a [u8]) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    readMapFields(bts, |field, bts| match field {
        "Info" => msgp::Wrap(info.UnmarshalMsg(bts), &["Info"]),
        "Cache" => usageReadLegacyEntries(cache, bts, &read_entry),
        _ => msgp::Wrap(msgp::Skip(bts), &[]),
    })
}

fn usageReadLegacyEntries<'a, E: Default>(
    cache: &mut HashMap<String, E>,
    bts: &'a [u8],
    read_entry: &impl Fn(&mut E, &'a [u8]) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    let (mut m, mut r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["Cache"])?;
    cache.clear();
    while m > 0 {
        m -= 1;
        let (k, r2) = msgp::Wrap(msgp::ReadStringBytes(r), &["Cache"])?;
        let mut e = E::default();
        r = msgp::Wrap(read_entry(&mut e, r2), &["Cache", &k])?;
        cache.insert(k, e);
    }
    Ok(r)
}

macro_rules! usage_cache_legacy {
    ($($cache:ident => $entry:ident),* $(,)?) => {
        $(
            impl $cache {
                pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
                    usageReadLegacyCache(&mut self.Info, &mut self.Cache, bts, $entry::UnmarshalMsg)
                }
            }
        )*
    };
}

usage_cache_legacy!(
    dataUsageCacheV2 => dataUsageEntryV2,
    dataUsageCacheV3 => dataUsageEntryV3,
    dataUsageCacheV4 => dataUsageEntryV4,
    dataUsageCacheV5 => dataUsageEntryV5,
    dataUsageCacheV6 => dataUsageEntryV6,
    dataUsageCacheV7 => dataUsageEntryV7,
);
