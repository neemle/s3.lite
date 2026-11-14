//! PORT OF go-src/cmd/bucket-replication-metrics_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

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

impl InQueueStats {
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

impl ProxyMetric {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 10);
        o = msgp::AppendString(o, "ptc");
        o = msgp::AppendUint64(o, (*(&z.PutTagTotal)) as u64);
        o = msgp::AppendString(o, "gtc");
        o = msgp::AppendUint64(o, (*(&z.GetTagTotal)) as u64);
        o = msgp::AppendString(o, "rtc");
        o = msgp::AppendUint64(o, (*(&z.RmvTagTotal)) as u64);
        o = msgp::AppendString(o, "gc");
        o = msgp::AppendUint64(o, (*(&z.GetTotal)) as u64);
        o = msgp::AppendString(o, "hc");
        o = msgp::AppendUint64(o, (*(&z.HeadTotal)) as u64);
        o = msgp::AppendString(o, "ptf");
        o = msgp::AppendUint64(o, (*(&z.PutTagFailedTotal)) as u64);
        o = msgp::AppendString(o, "gtf");
        o = msgp::AppendUint64(o, (*(&z.GetTagFailedTotal)) as u64);
        o = msgp::AppendString(o, "rtf");
        o = msgp::AppendUint64(o, (*(&z.RmvTagFailedTotal)) as u64);
        o = msgp::AppendString(o, "gf");
        o = msgp::AppendUint64(o, (*(&z.GetFailedTotal)) as u64);
        o = msgp::AppendString(o, "hf");
        o = msgp::AppendUint64(o, (*(&z.HeadFailedTotal)) as u64);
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
                "ptc" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["PutTagTotal"])?;
                    z.PutTagTotal = v as _;
                    bts = r;
                }
                "gtc" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["GetTagTotal"])?;
                    z.GetTagTotal = v as _;
                    bts = r;
                }
                "rtc" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["RmvTagTotal"])?;
                    z.RmvTagTotal = v as _;
                    bts = r;
                }
                "gc" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["GetTotal"])?;
                    z.GetTotal = v as _;
                    bts = r;
                }
                "hc" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["HeadTotal"])?;
                    z.HeadTotal = v as _;
                    bts = r;
                }
                "ptf" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["PutTagFailedTotal"])?;
                    z.PutTagFailedTotal = v as _;
                    bts = r;
                }
                "gtf" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["GetTagFailedTotal"])?;
                    z.GetTagFailedTotal = v as _;
                    bts = r;
                }
                "rtf" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["RmvTagFailedTotal"])?;
                    z.RmvTagFailedTotal = v as _;
                    bts = r;
                }
                "gf" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["GetFailedTotal"])?;
                    z.GetFailedTotal = v as _;
                    bts = r;
                }
                "hf" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["HeadFailedTotal"])?;
                    z.HeadFailedTotal = v as _;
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

