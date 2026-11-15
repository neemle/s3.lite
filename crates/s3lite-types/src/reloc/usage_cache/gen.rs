//! PORT OF go-src/cmd/data-usage-cache_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl allTierStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "ts");
        o = msgp::AppendMapHeader(o, (&z.Tiers).len() as u32);
        for (zv1, zv2) in (&z.Tiers).iter() {
            o = msgp::AppendString(o, zv1);
            o = msgp::Wrap(zv2.MarshalMsg(o), &[])?;
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "ts" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["Tiers"])?;
                        bts = r;
                        let mut zv5 = std::mem::take(&mut z.Tiers);
                        zv5.clear();
                        for _ in 0..n {
                            let mut zv3 = msgp::KeyDefault::key_default(&zv5);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Tiers"])?;
                            zv3 = v.into();
                            bts = r;
                            let mut zv4 = msgp::ValDefault::val_default(&zv5);
                            bts = msgp::Wrap(zv4.UnmarshalMsg(bts), &["Tiers"])?;
                            zv5.insert(zv3, zv4);
                        }
                        z.Tiers = zv5;
                    }
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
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
        o = msgp::AppendArrayHeader(o, (&z.cycleCompleted).len() as u32);
        for zv1 in (&z.cycleCompleted).iter() {
            o = msgp::AppendGoTime(o, (*zv1).clone());
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "current" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["current"])?;
                    z.current = v as _;
                    bts = r;
                }
                "next" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["next"])?;
                    z.next = v as _;
                    bts = r;
                }
                "started" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["started"])?;
                    z.started = v;
                    bts = r;
                }
                "cycleCompleted" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["cycleCompleted"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.cycleCompleted);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["cycleCompleted", &zv4.to_string()])?;
                            zv2 = v;
                            bts = r;
                            zv3.push(zv2);
                        }
                        z.cycleCompleted = zv3;
                    }
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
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
        o = msgp::Wrap((&z.Info).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "Cache");
        o = msgp::AppendMapHeader(o, (&z.Cache).len() as u32);
        for (zv1, zv2) in (&z.Cache).iter() {
            o = msgp::AppendString(o, zv1);
            o = msgp::Wrap(zv2.MarshalMsg(o), &[])?;
        }
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Info" => {
                    bts = msgp::Wrap(z.Info.UnmarshalMsg(bts), &["Info"])?;
                }
                "Cache" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["Cache"])?;
                        bts = r;
                        let mut zv5 = std::mem::take(&mut z.Cache);
                        zv5.clear();
                        for _ in 0..n {
                            let mut zv3 = msgp::KeyDefault::key_default(&zv5);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Cache"])?;
                            zv3 = v.into();
                            bts = r;
                            let mut zv4 = msgp::ValDefault::val_default(&zv5);
                            bts = msgp::Wrap(zv4.UnmarshalMsg(bts), &["Cache"])?;
                            zv5.insert(zv3, zv4);
                        }
                        z.Cache = zv5;
                    }
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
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
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Name" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Name"])?;
                    z.Name = v.into();
                    bts = r;
                }
                "NextCycle" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint32Bytes(bts), &["NextCycle"])?;
                    z.NextCycle = v as _;
                    bts = r;
                }
                "LastUpdate" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["LastUpdate"])?;
                    z.LastUpdate = v;
                    bts = r;
                }
                "SkipHealing" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["SkipHealing"])?;
                    z.SkipHealing = v;
                    bts = r;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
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
        o = msgp::AppendString(o, "ch");
        o = msgp::AppendArrayHeader(o, (&z.Children).len() as u32);
        for zv1 in (&z.Children).iter() {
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
        o = msgp::Wrap((&z.ObjSizes).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "vh");
        o = msgp::Wrap((&z.ObjVersions).MarshalMsg(o), &[])?;
        if !omitAllTierStats {
            o = msgp::AppendString(o, "ats");
            match (&z.AllTierStats).as_ref() {
                None => { o = msgp::AppendNil(o); }
                Some(zv2) => {
                o = msgp::Wrap(zv2.MarshalMsg(o), &[])?;
                }
            }
        }
        o = msgp::AppendString(o, "c");
        o = msgp::AppendBool(o, *(&z.Compacted));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        let mut zb0001Mask: u32 = 0;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "ch" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Children"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.Children);
                        zv3.clear();
                        for _ in 0..n {
                            let (k, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Children"])?;
                            zv3.insert(k);
                            bts = r;
                        }
                        z.Children = zv3;
                    }
                }
                "sz" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Size"])?;
                    z.Size = v as _;
                    bts = r;
                }
                "os" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["Objects"])?;
                    z.Objects = v as _;
                    bts = r;
                }
                "vs" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["Versions"])?;
                    z.Versions = v as _;
                    bts = r;
                }
                "dms" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["DeleteMarkers"])?;
                    z.DeleteMarkers = v as _;
                    bts = r;
                }
                "szs" => {
                    bts = msgp::Wrap(z.ObjSizes.UnmarshalMsg(bts), &["ObjSizes"])?;
                }
                "vh" => {
                    bts = msgp::Wrap(z.ObjVersions.UnmarshalMsg(bts), &["ObjVersions"])?;
                }
                "ats" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.AllTierStats = None;
                    } else {
                        let mut zv4 = msgp::opt_box_default(&z.AllTierStats);
                        bts = msgp::Wrap(zv4.UnmarshalMsg(bts), &["AllTierStats"])?;
                        z.AllTierStats = Some(Box::new(zv4));
                    }
                    zb0001Mask |= 0x1;
                }
                "c" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Compacted"])?;
                    z.Compacted = v;
                    bts = r;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        // Clear omitted fields.
        if (zb0001Mask & 0x1) == 0 {
            z.AllTierStats = Default::default();
        }
        Ok(bts)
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
        o = msgp::AppendArrayHeader(o, (&self.0).len() as u32);
        for zv5 in (&self.0).iter() {
            o = msgp::AppendUint64(o, (*zv5) as u64);
        }
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let mut bts = bts;
        {
            let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["sizeHistogram"])?;
            bts = r;
            if n as usize != self.0.len() {
                return Err(Error::new(msgp::ArrayError { Wanted: self.0.len() as u32, Got: n }));
            }
            for zv6 in 0..n {
                let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["sizeHistogram", &zv6.to_string()])?;
                self.0[zv6 as usize] = v as _;
                bts = r;
            }
        }
        Ok(bts)
    }
}

impl sizeHistogramV1 {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendArrayHeader(o, (&self.0).len() as u32);
        for zv7 in (&self.0).iter() {
            o = msgp::AppendUint64(o, (*zv7) as u64);
        }
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let mut bts = bts;
        {
            let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["sizeHistogramV1"])?;
            bts = r;
            if n as usize != self.0.len() {
                return Err(Error::new(msgp::ArrayError { Wanted: self.0.len() as u32, Got: n }));
            }
            for zv8 in 0..n {
                let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["sizeHistogramV1", &zv8.to_string()])?;
                self.0[zv8 as usize] = v as _;
                bts = r;
            }
        }
        Ok(bts)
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
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "ts" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["TotalSize"])?;
                    z.TotalSize = v as _;
                    bts = r;
                }
                "nv" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["NumVersions"])?;
                    z.NumVersions = v as _;
                    bts = r;
                }
                "no" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["NumObjects"])?;
                    z.NumObjects = v as _;
                    bts = r;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl versionsHistogram {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendArrayHeader(o, (&self.0).len() as u32);
        for zv1 in (&self.0).iter() {
            o = msgp::AppendUint64(o, (*zv1) as u64);
        }
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let mut bts = bts;
        {
            let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["versionsHistogram"])?;
            bts = r;
            if n as usize != self.0.len() {
                return Err(Error::new(msgp::ArrayError { Wanted: self.0.len() as u32, Got: n }));
            }
            for zv2 in 0..n {
                let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["versionsHistogram", &zv2.to_string()])?;
                self.0[zv2 as usize] = v as _;
                bts = r;
            }
        }
        Ok(bts)
    }
}


// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): dataUsageEntryV2 .. dataUsageEntryV7 and dataUsageCacheV2 .. dataUsageCacheV7. Go generates only the
// decoders for these legacy types (`msgp:encode ignore`, `msgp:marshal ignore`), used by dataUsageCache.deserialize
// to migrate caches written by older servers. V2..V6 entries are tuples (arrays), V7 is a map with short keys.

/// dataUsageHashMap.UnmarshalMsg: a map[string]struct{} that Go writes as an array of its keys.
fn usageReadChildren<'a>(bts: &'a [u8]) -> Result<(dataUsageHashMap, &'a [u8])> {
    let (n, mut bts) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Children"])?;
    let mut m = dataUsageHashMap::new();
    for _ in 0..n {
        let (k, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Children"])?;
        m.insert(k);
        bts = r;
    }
    Ok((m, bts))
}

fn usageTupleHeader<'a>(bts: &'a [u8], want: u32) -> Result<&'a [u8]> {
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
        let (mut n, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        // clearomitted: a key that is absent decodes as the zero value (the allTierStats pointer is `omitempty`)
        z.AllTierStats = None;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "ch" => (z.Children, bts) = usageReadChildren(bts)?,
                "sz" => (z.Size, bts) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Size"])?,
                "os" => (z.Objects, bts) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["Objects"])?,
                "vs" => (z.Versions, bts) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["Versions"])?,
                "dms" => (z.DeleteMarkers, bts) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["DeleteMarkers"])?,
                "szs" => bts = msgp::Wrap(z.ObjSizes.UnmarshalMsg(bts), &["ObjSizes"])?,
                "vh" => bts = msgp::Wrap(z.ObjVersions.UnmarshalMsg(bts), &["ObjVersions"])?,
                "ats" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::Wrap(msgp::ReadNilBytes(bts), &["AllTierStats"])?;
                        z.AllTierStats = None;
                    } else {
                        let mut a = allTierStats::default();
                        bts = msgp::Wrap(a.UnmarshalMsg(bts), &["AllTierStats"])?;
                        z.AllTierStats = Some(Box::new(a));
                    }
                }
                "c" => (z.Compacted, bts) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Compacted"])?,
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

macro_rules! usage_cache_legacy {
    ($($cache:ident => $entry:ident),* $(,)?) => {
        $(
            impl $cache {
                pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
                    let z = self;
                    let (mut n, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
                    while n > 0 {
                        n -= 1;
                        let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
                        bts = rest;
                        match msgp::UnsafeString(field) {
                            "Info" => bts = msgp::Wrap(z.Info.UnmarshalMsg(bts), &["Info"])?,
                            "Cache" => {
                                let (mut m, mut r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["Cache"])?;
                                z.Cache.clear();
                                while m > 0 {
                                    m -= 1;
                                    let (k, r2) = msgp::Wrap(msgp::ReadStringBytes(r), &["Cache"])?;
                                    let mut e = $entry::default();
                                    r = msgp::Wrap(e.UnmarshalMsg(r2), &["Cache", &k])?;
                                    z.Cache.insert(k, e);
                                }
                                bts = r;
                            }
                            _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
                        }
                    }
                    Ok(bts)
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
