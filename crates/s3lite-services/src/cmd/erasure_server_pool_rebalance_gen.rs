//! PORT OF go-src/cmd/erasure-server-pool-rebalance_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl rebalSaveOpts {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendUint8(o, (*(&self.0)) as u8);
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let mut bts = bts;
        let (v, r) = msgp::Wrap(msgp::ReadUint8Bytes(bts), &["rebalSaveOpts"])?;
        self.0 = v as _;
        bts = r;
        Ok(bts)
    }
}

impl rebalStatus {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendUint8(o, (*(&self.0)) as u8);
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let mut bts = bts;
        let (v, r) = msgp::Wrap(msgp::ReadUint8Bytes(bts), &["rebalStatus"])?;
        self.0 = v as _;
        bts = r;
        Ok(bts)
    }
}

impl rebalanceInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "startTs");
        o = msgp::AppendGoTime(o, (*(&z.StartTime)).clone());
        o = msgp::AppendString(o, "stopTs");
        o = msgp::AppendGoTime(o, (*(&z.EndTime)).clone());
        o = msgp::AppendString(o, "status");
        o = msgp::Wrap((&z.Status).MarshalMsg(o), &[])?;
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
                "startTs" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["StartTime"])?;
                    z.StartTime = v;
                    bts = r;
                }
                "stopTs" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["EndTime"])?;
                    z.EndTime = v;
                    bts = r;
                }
                "status" => {
                    bts = msgp::Wrap(z.Status.UnmarshalMsg(bts), &["Status"])?;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl rebalanceMeta {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 4);
        o = msgp::AppendString(o, "stopTs");
        o = msgp::AppendGoTime(o, (*(&z.StoppedAt)).clone());
        o = msgp::AppendString(o, "id");
        o = msgp::AppendString(o, (&z.ID));
        o = msgp::AppendString(o, "pf");
        o = msgp::AppendFloat64(o, *(&z.PercentFreeGoal) as f64);
        o = msgp::AppendString(o, "rss");
        o = msgp::AppendArrayHeader(o, (&z.PoolStats).len() as u32);
        for zv1 in (&z.PoolStats).iter() {
            match zv1.as_ref() {
                None => { o = msgp::AppendNil(o); }
                Some(zv2) => {
                o = msgp::Wrap(zv2.MarshalMsg(o), &[])?;
                }
            }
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
                "stopTs" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["StoppedAt"])?;
                    z.StoppedAt = v;
                    bts = r;
                }
                "id" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ID"])?;
                    z.ID = v.into();
                    bts = r;
                }
                "pf" => {
                    let (v, r) = msgp::Wrap(msgp::ReadFloat64Bytes(bts), &["PercentFreeGoal"])?;
                    z.PercentFreeGoal = v as _;
                    bts = r;
                }
                "rss" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["PoolStats"])?;
                        bts = r;
                        let mut zv4 = std::mem::take(&mut z.PoolStats);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            if msgp::IsNil(bts) {
                                bts = msgp::ReadNilBytes(bts)?;
                                zv3 = None;
                            } else {
                                let mut zv6 = msgp::opt_default(&zv3);
                                bts = msgp::Wrap(zv6.UnmarshalMsg(bts), &["PoolStats", &zv5.to_string()])?;
                                zv3 = Some(zv6);
                            }
                            zv4.push(zv3);
                        }
                        z.PoolStats = zv4;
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

impl rebalanceMetric {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendUint8(o, (*(&self.0)) as u8);
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let mut bts = bts;
        let (v, r) = msgp::Wrap(msgp::ReadUint8Bytes(bts), &["rebalanceMetric"])?;
        self.0 = v as _;
        bts = r;
        Ok(bts)
    }
}

impl rebalanceMetrics {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 0);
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
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl rebalanceStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 11);
        o = msgp::AppendString(o, "ifs");
        o = msgp::AppendUint64(o, (*(&z.InitFreeSpace)) as u64);
        o = msgp::AppendString(o, "ic");
        o = msgp::AppendUint64(o, (*(&z.InitCapacity)) as u64);
        o = msgp::AppendString(o, "bus");
        o = msgp::AppendArrayHeader(o, (&z.Buckets).len() as u32);
        for zv1 in (&z.Buckets).iter() {
            o = msgp::AppendString(o, zv1);
        }
        o = msgp::AppendString(o, "rbs");
        o = msgp::AppendArrayHeader(o, (&z.RebalancedBuckets).len() as u32);
        for zv2 in (&z.RebalancedBuckets).iter() {
            o = msgp::AppendString(o, zv2);
        }
        o = msgp::AppendString(o, "bu");
        o = msgp::AppendString(o, (&z.Bucket));
        o = msgp::AppendString(o, "ob");
        o = msgp::AppendString(o, (&z.Object));
        o = msgp::AppendString(o, "no");
        o = msgp::AppendUint64(o, (*(&z.NumObjects)) as u64);
        o = msgp::AppendString(o, "nv");
        o = msgp::AppendUint64(o, (*(&z.NumVersions)) as u64);
        o = msgp::AppendString(o, "bs");
        o = msgp::AppendUint64(o, (*(&z.Bytes)) as u64);
        o = msgp::AppendString(o, "par");
        o = msgp::AppendBool(o, *(&z.Participating));
        o = msgp::AppendString(o, "inf");
        o = msgp::Wrap((&z.Info).MarshalMsg(o), &[])?;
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
                "ifs" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["InitFreeSpace"])?;
                    z.InitFreeSpace = v as _;
                    bts = r;
                }
                "ic" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["InitCapacity"])?;
                    z.InitCapacity = v as _;
                    bts = r;
                }
                "bus" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Buckets"])?;
                        bts = r;
                        let mut zv4 = std::mem::take(&mut z.Buckets);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Buckets", &zv5.to_string()])?;
                            zv3 = v.into();
                            bts = r;
                            zv4.push(zv3);
                        }
                        z.Buckets = zv4;
                    }
                }
                "rbs" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["RebalancedBuckets"])?;
                        bts = r;
                        let mut zv7 = std::mem::take(&mut z.RebalancedBuckets);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["RebalancedBuckets", &zv8.to_string()])?;
                            zv6 = v.into();
                            bts = r;
                            zv7.push(zv6);
                        }
                        z.RebalancedBuckets = zv7;
                    }
                }
                "bu" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Bucket"])?;
                    z.Bucket = v.into();
                    bts = r;
                }
                "ob" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Object"])?;
                    z.Object = v.into();
                    bts = r;
                }
                "no" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["NumObjects"])?;
                    z.NumObjects = v as _;
                    bts = r;
                }
                "nv" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["NumVersions"])?;
                    z.NumVersions = v as _;
                    bts = r;
                }
                "bs" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["Bytes"])?;
                    z.Bytes = v as _;
                    bts = r;
                }
                "par" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Participating"])?;
                    z.Participating = v;
                    bts = r;
                }
                "inf" => {
                    bts = msgp::Wrap(z.Info.UnmarshalMsg(bts), &["Info"])?;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

// MANUAL(msgp_gen): rstats: named slice type []*rebalanceStats (needs a manual codec)

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): rstats is a Go slice type ([]*rebalanceStats); the Rust alias of Vec<Option<rebalanceStats>>
// cannot carry methods, so the codec is a pair of free functions. A nil element is a msgpack nil.
pub fn rstats_MarshalMsg(z: &rstats, b: Vec<u8>) -> Result<Vec<u8>> {
    let mut o = b;
    o = msgp::AppendArrayHeader(o, z.len() as u32);
    for (i, v) in z.iter().enumerate() {
        match v {
            None => o = msgp::AppendNil(o),
            Some(s) => o = msgp::Wrap(s.MarshalMsg(o), &[&i.to_string()])?,
        }
    }
    Ok(o)
}

pub fn rstats_UnmarshalMsg<'a>(z: &mut rstats, bts: &'a [u8]) -> Result<&'a [u8]> {
    let (n, mut bts) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &[])?;
    if n as usize > bts.len() {
        return Err(msgp::ErrShortBytes());
    }
    z.clear();
    for i in 0..n {
        if msgp::IsNil(bts) {
            bts = msgp::ReadNilBytes(bts)?;
            z.push(None);
        } else {
            let mut s = rebalanceStats::default();
            bts = msgp::Wrap(s.UnmarshalMsg(bts), &[&i.to_string()])?;
            z.push(Some(s));
        }
    }
    Ok(bts)
}
