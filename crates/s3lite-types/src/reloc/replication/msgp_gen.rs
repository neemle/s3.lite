//! msgp codecs of the replication vocabulary; moved here with the types from the cmd `*_gen.rs` files.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl ReplicateDecision {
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

impl ReplicationState {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 10);
        o = msgp::AppendString(o, "ReplicaTimeStamp");
        o = msgp::AppendGoTime(o, (*(&z.ReplicaTimeStamp)).clone());
        o = msgp::AppendString(o, "ReplicaStatus");
        o = msgp::AppendString(o, (&((&z.ReplicaStatus)).0));
        o = msgp::AppendString(o, "DeleteMarker");
        o = msgp::AppendBool(o, *(&z.DeleteMarker));
        o = msgp::AppendString(o, "ReplicationTimeStamp");
        o = msgp::AppendGoTime(o, (*(&z.ReplicationTimeStamp)).clone());
        o = msgp::AppendString(o, "ReplicationStatusInternal");
        o = msgp::AppendString(o, (&z.ReplicationStatusInternal));
        o = msgp::AppendString(o, "VersionPurgeStatusInternal");
        o = msgp::AppendString(o, (&z.VersionPurgeStatusInternal));
        o = msgp::AppendString(o, "ReplicateDecisionStr");
        o = msgp::AppendString(o, (&z.ReplicateDecisionStr));
        o = msgp::AppendString(o, "Targets");
        o = msgp::AppendMapHeader(o, (&z.Targets).len() as u32);
        for (zv1, zv2) in (&z.Targets).iter() {
            o = msgp::AppendString(o, zv1);
            o = msgp::AppendString(o, (&(zv2).0));
        }
        o = msgp::AppendString(o, "PurgeTargets");
        o = msgp::AppendMapHeader(o, (&z.PurgeTargets).len() as u32);
        for (zv3, zv4) in (&z.PurgeTargets).iter() {
            o = msgp::AppendString(o, zv3);
            o = msgp::AppendString(o, (&(zv4).0));
        }
        o = msgp::AppendString(o, "ResetStatusesMap");
        o = msgp::AppendMapHeader(o, (&z.ResetStatusesMap).len() as u32);
        for (zv5, zv6) in (&z.ResetStatusesMap).iter() {
            o = msgp::AppendString(o, zv5);
            o = msgp::AppendString(o, zv6);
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
                "ReplicaTimeStamp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["ReplicaTimeStamp"])?;
                    z.ReplicaTimeStamp = v;
                    bts = r;
                }
                "ReplicaStatus" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ReplicaStatus"])?;
                    z.ReplicaStatus.0 = v.into();
                    bts = r;
                }
                "DeleteMarker" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["DeleteMarker"])?;
                    z.DeleteMarker = v;
                    bts = r;
                }
                "ReplicationTimeStamp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["ReplicationTimeStamp"])?;
                    z.ReplicationTimeStamp = v;
                    bts = r;
                }
                "ReplicationStatusInternal" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ReplicationStatusInternal"])?;
                    z.ReplicationStatusInternal = v.into();
                    bts = r;
                }
                "VersionPurgeStatusInternal" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["VersionPurgeStatusInternal"])?;
                    z.VersionPurgeStatusInternal = v.into();
                    bts = r;
                }
                "ReplicateDecisionStr" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ReplicateDecisionStr"])?;
                    z.ReplicateDecisionStr = v.into();
                    bts = r;
                }
                "Targets" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["Targets"])?;
                        bts = r;
                        let mut zv9 = std::mem::take(&mut z.Targets);
                        zv9.clear();
                        for _ in 0..n {
                            let mut zv7 = msgp::KeyDefault::key_default(&zv9);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Targets"])?;
                            zv7 = v.into();
                            bts = r;
                            let mut zv8 = msgp::ValDefault::val_default(&zv9);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Targets"])?;
                            zv8.0 = v.into();
                            bts = r;
                            zv9.insert(zv7, zv8);
                        }
                        z.Targets = zv9;
                    }
                }
                "PurgeTargets" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["PurgeTargets"])?;
                        bts = r;
                        let mut zv12 = std::mem::take(&mut z.PurgeTargets);
                        zv12.clear();
                        for _ in 0..n {
                            let mut zv10 = msgp::KeyDefault::key_default(&zv12);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["PurgeTargets"])?;
                            zv10 = v.into();
                            bts = r;
                            let mut zv11 = msgp::ValDefault::val_default(&zv12);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["PurgeTargets"])?;
                            zv11.0 = v.into();
                            bts = r;
                            zv12.insert(zv10, zv11);
                        }
                        z.PurgeTargets = zv12;
                    }
                }
                "ResetStatusesMap" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["ResetStatusesMap"])?;
                        bts = r;
                        let mut zv15 = std::mem::take(&mut z.ResetStatusesMap);
                        zv15.clear();
                        for _ in 0..n {
                            let mut zv13 = msgp::KeyDefault::key_default(&zv15);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ResetStatusesMap"])?;
                            zv13 = v.into();
                            bts = r;
                            let mut zv14 = msgp::ValDefault::val_default(&zv15);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ResetStatusesMap"])?;
                            zv14 = v.into();
                            bts = r;
                            zv15.insert(zv13, zv14);
                        }
                        z.ResetStatusesMap = zv15;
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

impl ResyncDecision {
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

impl ResyncTargetDecision {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "Replicate");
        o = msgp::AppendBool(o, *(&z.Replicate));
        o = msgp::AppendString(o, "ResetID");
        o = msgp::AppendString(o, (&z.ResetID));
        o = msgp::AppendString(o, "ResetBeforeDate");
        o = msgp::AppendGoTime(o, (*(&z.ResetBeforeDate)).clone());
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
                "Replicate" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Replicate"])?;
                    z.Replicate = v;
                    bts = r;
                }
                "ResetID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ResetID"])?;
                    z.ResetID = v.into();
                    bts = r;
                }
                "ResetBeforeDate" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["ResetBeforeDate"])?;
                    z.ResetBeforeDate = v;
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

impl ActiveWorkerStat {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "Curr");
        o = msgp::AppendInt(o, (*(&z.Curr)) as i64);
        o = msgp::AppendString(o, "Avg");
        o = msgp::AppendFloat32(o, *(&z.Avg) as f32);
        o = msgp::AppendString(o, "Max");
        o = msgp::AppendInt(o, (*(&z.Max)) as i64);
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
                "Curr" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Curr"])?;
                    z.Curr = v as _;
                    bts = r;
                }
                "Avg" => {
                    let (v, r) = msgp::Wrap(msgp::ReadFloat32Bytes(bts), &["Avg"])?;
                    z.Avg = v as _;
                    bts = r;
                }
                "Max" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Max"])?;
                    z.Max = v as _;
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

impl InQueueMetric {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "cq");
        o = msgp::Wrap((&z.Curr).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "aq");
        o = msgp::Wrap((&z.Avg).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "pq");
        o = msgp::Wrap((&z.Max).MarshalMsg(o), &[])?;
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
                "cq" => {
                    bts = msgp::Wrap(z.Curr.UnmarshalMsg(bts), &["Curr"])?;
                }
                "aq" => {
                    bts = msgp::Wrap(z.Avg.UnmarshalMsg(bts), &["Avg"])?;
                }
                "pq" => {
                    bts = msgp::Wrap(z.Max.UnmarshalMsg(bts), &["Max"])?;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl QStat {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "Count");
        o = msgp::AppendFloat64(o, *(&z.Count) as f64);
        o = msgp::AppendString(o, "Bytes");
        o = msgp::AppendFloat64(o, *(&z.Bytes) as f64);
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
                "Count" => {
                    let (v, r) = msgp::Wrap(msgp::ReadFloat64Bytes(bts), &["Count"])?;
                    z.Count = v as _;
                    bts = r;
                }
                "Bytes" => {
                    let (v, r) = msgp::Wrap(msgp::ReadFloat64Bytes(bts), &["Bytes"])?;
                    z.Bytes = v as _;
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

impl ReplicationMRFStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "LastFailedCount");
        o = msgp::AppendUint64(o, (*(&z.LastFailedCount)) as u64);
        o = msgp::AppendString(o, "TotalDroppedCount");
        o = msgp::AppendUint64(o, (*(&z.TotalDroppedCount)) as u64);
        o = msgp::AppendString(o, "TotalDroppedBytes");
        o = msgp::AppendUint64(o, (*(&z.TotalDroppedBytes)) as u64);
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
                "LastFailedCount" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["LastFailedCount"])?;
                    z.LastFailedCount = v as _;
                    bts = r;
                }
                "TotalDroppedCount" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["TotalDroppedCount"])?;
                    z.TotalDroppedCount = v as _;
                    bts = r;
                }
                "TotalDroppedBytes" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["TotalDroppedBytes"])?;
                    z.TotalDroppedBytes = v as _;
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

impl SMA {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "CAvg");
        o = msgp::AppendFloat64(o, *(&z.CAvg) as f64);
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
                "CAvg" => {
                    let (v, r) = msgp::Wrap(msgp::ReadFloat64Bytes(bts), &["CAvg"])?;
                    z.CAvg = v as _;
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

impl XferStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 4);
        o = msgp::AppendString(o, "cr");
        o = msgp::AppendFloat64(o, *(&z.Curr) as f64);
        o = msgp::AppendString(o, "av");
        o = msgp::AppendFloat64(o, *(&z.Avg) as f64);
        o = msgp::AppendString(o, "p");
        o = msgp::AppendFloat64(o, *(&z.Peak) as f64);
        o = msgp::AppendString(o, "n");
        o = msgp::AppendInt64(o, (*(&z.N)) as i64);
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
                "cr" => {
                    let (v, r) = msgp::Wrap(msgp::ReadFloat64Bytes(bts), &["Curr"])?;
                    z.Curr = v as _;
                    bts = r;
                }
                "av" => {
                    let (v, r) = msgp::Wrap(msgp::ReadFloat64Bytes(bts), &["Avg"])?;
                    z.Avg = v as _;
                    bts = r;
                }
                "p" => {
                    let (v, r) = msgp::Wrap(msgp::ReadFloat64Bytes(bts), &["Peak"])?;
                    z.Peak = v as _;
                    bts = r;
                }
                "n" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["N"])?;
                    z.N = v as _;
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

impl ReplicationLastHour {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "Totals");
        o = msgp::AppendArrayHeader(o, (&z.Totals).len() as u32);
        for zv1 in (&z.Totals).iter() {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendString(o, "LastMin");
        o = msgp::AppendInt64(o, (*(&z.LastMin)) as i64);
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
                "Totals" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Totals"])?;
                        bts = r;
                        if n as usize != z.Totals.len() {
                            return Err(Error::new(msgp::ArrayError { Wanted: z.Totals.len() as u32, Got: n }));
                        }
                        for zv2 in 0..n {
                            bts = msgp::Wrap(z.Totals[zv2 as usize].UnmarshalMsg(bts), &["Totals", &zv2.to_string()])?;
                        }
                    }
                }
                "LastMin" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["LastMin"])?;
                    z.LastMin = v as _;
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

impl ReplicationLastMinute {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "LastMinute");
        o = msgp::Wrap((&z.LastMinute).MarshalMsg(o), &[])?;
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
                "LastMinute" => {
                    bts = msgp::Wrap(z.LastMinute.UnmarshalMsg(bts), &["LastMinute"])?;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl RStat {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "Count");
        o = msgp::AppendInt64(o, (*(&z.Count)) as i64);
        o = msgp::AppendString(o, "Bytes");
        o = msgp::AppendInt64(o, (*(&z.Bytes)) as i64);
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
                "Count" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Count"])?;
                    z.Count = v as _;
                    bts = r;
                }
                "Bytes" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Bytes"])?;
                    z.Bytes = v as _;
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

impl RTimedMetrics {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 4);
        o = msgp::AppendString(o, "LastHour");
        o = msgp::Wrap((&z.LastHour).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "SinceUptime");
        o = msgp::Wrap((&z.SinceUptime).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "LastMinute");
        o = msgp::Wrap((&z.LastMinute).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "ErrCounts");
        o = msgp::AppendMapHeader(o, (&z.ErrCounts).len() as u32);
        for (zv1, zv2) in (&z.ErrCounts).iter() {
            o = msgp::AppendString(o, zv1);
            o = msgp::AppendInt(o, (*zv2) as i64);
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
                "LastHour" => {
                    bts = msgp::Wrap(z.LastHour.UnmarshalMsg(bts), &["LastHour"])?;
                }
                "SinceUptime" => {
                    bts = msgp::Wrap(z.SinceUptime.UnmarshalMsg(bts), &["SinceUptime"])?;
                }
                "LastMinute" => {
                    bts = msgp::Wrap(z.LastMinute.UnmarshalMsg(bts), &["LastMinute"])?;
                }
                "ErrCounts" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["ErrCounts"])?;
                        bts = r;
                        let mut zv5 = std::mem::take(&mut z.ErrCounts);
                        zv5.clear();
                        for _ in 0..n {
                            let mut zv3 = msgp::KeyDefault::key_default(&zv5);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ErrCounts"])?;
                            zv3 = v.into();
                            bts = r;
                            let mut zv4 = msgp::ValDefault::val_default(&zv5);
                            let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["ErrCounts"])?;
                            zv4 = v as _;
                            bts = r;
                            zv5.insert(zv3, zv4);
                        }
                        z.ErrCounts = zv5;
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
