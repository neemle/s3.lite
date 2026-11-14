//! PORT OF go-src/cmd/bucket-stats_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl ReplQNodeStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 7);
        o = msgp::AppendString(o, "NodeName");
        o = msgp::AppendString(o, (&z.NodeName));
        o = msgp::AppendString(o, "Uptime");
        o = msgp::AppendInt64(o, (*(&z.Uptime)) as i64);
        o = msgp::AppendString(o, "ActiveWorkers");
        o = msgp::Wrap((&z.ActiveWorkers).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "XferStats");
        o = msgp::AppendMapHeader(o, (&z.XferStats).len() as u32);
        for (zv1, zv2) in (&z.XferStats).iter() {
            o = msgp::AppendString(o, zv1);
            o = msgp::Wrap(zv2.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendString(o, "TgtXferStats");
        o = msgp::AppendMapHeader(o, (&z.TgtXferStats).len() as u32);
        for (zv3, zv4) in (&z.TgtXferStats).iter() {
            o = msgp::AppendString(o, zv3);
            o = msgp::AppendMapHeader(o, zv4.len() as u32);
            for (zv5, zv6) in zv4.iter() {
                o = msgp::AppendString(o, zv5);
                o = msgp::Wrap(zv6.MarshalMsg(o), &[])?;
            }
        }
        o = msgp::AppendString(o, "QStats");
        o = msgp::Wrap((&z.QStats).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "MRFStats");
        o = msgp::Wrap((&z.MRFStats).MarshalMsg(o), &[])?;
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
                "NodeName" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["NodeName"])?;
                    z.NodeName = v.into();
                    bts = r;
                }
                "Uptime" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Uptime"])?;
                    z.Uptime = v as _;
                    bts = r;
                }
                "ActiveWorkers" => {
                    bts = msgp::Wrap(z.ActiveWorkers.UnmarshalMsg(bts), &["ActiveWorkers"])?;
                }
                "XferStats" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["XferStats"])?;
                        bts = r;
                        let mut zv9 = std::mem::take(&mut z.XferStats);
                        zv9.clear();
                        for _ in 0..n {
                            let mut zv7 = msgp::KeyDefault::key_default(&zv9);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["XferStats"])?;
                            zv7 = v.into();
                            bts = r;
                            let mut zv8 = msgp::ValDefault::val_default(&zv9);
                            bts = msgp::Wrap(zv8.UnmarshalMsg(bts), &["XferStats"])?;
                            zv9.insert(zv7, zv8);
                        }
                        z.XferStats = zv9;
                    }
                }
                "TgtXferStats" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["TgtXferStats"])?;
                        bts = r;
                        let mut zv12 = std::mem::take(&mut z.TgtXferStats);
                        zv12.clear();
                        for _ in 0..n {
                            let mut zv10 = msgp::KeyDefault::key_default(&zv12);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["TgtXferStats"])?;
                            zv10 = v.into();
                            bts = r;
                            let mut zv11 = msgp::ValDefault::val_default(&zv12);
                            {
                                let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["TgtXferStats"])?;
                                bts = r;
                                let mut zv15 = std::mem::take(&mut zv11);
                                zv15.clear();
                                for _ in 0..n {
                                    let mut zv13 = msgp::KeyDefault::key_default(&zv15);
                                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["TgtXferStats"])?;
                                    zv13 = v.into();
                                    bts = r;
                                    let mut zv14 = msgp::ValDefault::val_default(&zv15);
                                    bts = msgp::Wrap(zv14.UnmarshalMsg(bts), &["TgtXferStats"])?;
                                    zv15.insert(zv13, zv14);
                                }
                                zv11 = zv15;
                            }
                            zv12.insert(zv10, zv11);
                        }
                        z.TgtXferStats = zv12;
                    }
                }
                "QStats" => {
                    bts = msgp::Wrap(z.QStats.UnmarshalMsg(bts), &["QStats"])?;
                }
                "MRFStats" => {
                    bts = msgp::Wrap(z.MRFStats.UnmarshalMsg(bts), &["MRFStats"])?;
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

impl ReplicationLatency {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "UploadHistogram");
        o = msgp::Wrap((&z.UploadHistogram).MarshalMsg(o), &[])?;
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
                "UploadHistogram" => {
                    bts = msgp::Wrap(z.UploadHistogram.UnmarshalMsg(bts), &["UploadHistogram"])?;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl ReplicationQueueStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "Nodes");
        o = msgp::AppendArrayHeader(o, (&z.Nodes).len() as u32);
        for zv1 in (&z.Nodes).iter() {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendString(o, "Uptime");
        o = msgp::AppendInt64(o, (*(&z.Uptime)) as i64);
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
                "Nodes" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Nodes"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.Nodes);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            bts = msgp::Wrap(zv2.UnmarshalMsg(bts), &["Nodes", &zv4.to_string()])?;
                            zv3.push(zv2);
                        }
                        z.Nodes = zv3;
                    }
                }
                "Uptime" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Uptime"])?;
                    z.Uptime = v as _;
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

// MANUAL(msgp_gen): BucketReplicationStat: external type madmin.TimedErrStats (codec lives in a library not present in go-src)
// MANUAL(msgp_gen): BucketReplicationStats: pointer field with non-Option Rust type BucketReplicationStat
// MANUAL(msgp_gen): RMetricName: Rust alias of String: fields are encoded inline
// MANUAL(msgp_gen): BucketStats: embeds manual type BucketReplicationStats
// MANUAL(msgp_gen): BucketStatsMap: embeds manual type BucketStats

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): madmin.RStat / madmin.TimedErrStats / madmin.LatencyStat. UNVERIFIED: the madmin-go module
// (v3.0.110) is not vendored in go-src, so the wire names are the Go field names (RStat: Count, Bytes;
// TimedErrStats: LastMinute, LastHour, Totals, ErrCounts; LatencyStat: Curr, Avg, Max). The decoders also
// accept the json tag spelling of these fields. Field order and types come from the Rust port of the module.
impl crate::madmin::RStat {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "Count");
        o = msgp::AppendFloat64(o, self.Count);
        o = msgp::AppendString(o, "Bytes");
        o = msgp::AppendInt64(o, self.Bytes);
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (mut n, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Count" | "count" => {
                    let (v, r) = msgp::Wrap(msgp::ReadFloat64Bytes(bts), &["Count"])?;
                    self.Count = v;
                    bts = r;
                }
                "Bytes" | "bytes" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Bytes"])?;
                    self.Bytes = v;
                    bts = r;
                }
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

impl crate::madmin::TimedErrStats {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendMapHeader(o, 4);
        o = msgp::AppendString(o, "LastMinute");
        o = msgp::Wrap(self.LastMinute.MarshalMsg(o), &["LastMinute"])?;
        o = msgp::AppendString(o, "LastHour");
        o = msgp::Wrap(self.LastHour.MarshalMsg(o), &["LastHour"])?;
        o = msgp::AppendString(o, "Totals");
        o = msgp::Wrap(self.Totals.MarshalMsg(o), &["Totals"])?;
        o = msgp::AppendString(o, "ErrCounts");
        o = msgp::AppendMapHeader(o, self.ErrCounts.len() as u32);
        for (k, v) in self.ErrCounts.iter() {
            o = msgp::AppendString(o, k);
            o = msgp::AppendInt(o, *v as i64);
        }
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (mut n, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "LastMinute" | "lastMinute" => bts = msgp::Wrap(self.LastMinute.UnmarshalMsg(bts), &["LastMinute"])?,
                "LastHour" | "lastHour" => bts = msgp::Wrap(self.LastHour.UnmarshalMsg(bts), &["LastHour"])?,
                "Totals" | "totals" => bts = msgp::Wrap(self.Totals.UnmarshalMsg(bts), &["Totals"])?,
                "ErrCounts" | "errCounts" => {
                    // Go: a nil map decodes as an empty one here (the Rust field has no nil)
                    self.ErrCounts.clear();
                    if msgp::IsNil(bts) {
                        bts = msgp::Wrap(msgp::ReadNilBytes(bts), &["ErrCounts"])?;
                    } else {
                        let (mut m, mut r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["ErrCounts"])?;
                        while m > 0 {
                            m -= 1;
                            let (k, r2) = msgp::Wrap(msgp::ReadStringBytes(r), &["ErrCounts"])?;
                            let (v, r3) = msgp::Wrap(msgp::ReadIntBytes(r2), &["ErrCounts", &k])?;
                            self.ErrCounts.insert(k, v as i32);
                            r = r3;
                        }
                        bts = r;
                    }
                }
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

impl crate::madmin::LatencyStat {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "Curr");
        o = msgp::AppendDuration(o, self.Curr.as_nanos() as i64);
        o = msgp::AppendString(o, "Avg");
        o = msgp::AppendDuration(o, self.Avg.as_nanos() as i64);
        o = msgp::AppendString(o, "Max");
        o = msgp::AppendDuration(o, self.Max.as_nanos() as i64);
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (mut n, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Curr" | "curr" => {
                    let (v, r) = msgp::Wrap(msgp::ReadDurationBytes(bts), &["Curr"])?;
                    self.Curr = std::time::Duration::from_nanos(v.max(0) as u64);
                    bts = r;
                }
                "Avg" | "avg" => {
                    let (v, r) = msgp::Wrap(msgp::ReadDurationBytes(bts), &["Avg"])?;
                    self.Avg = std::time::Duration::from_nanos(v.max(0) as u64);
                    bts = r;
                }
                "Max" | "max" => {
                    let (v, r) = msgp::Wrap(msgp::ReadDurationBytes(bts), &["Max"])?;
                    self.Max = std::time::Duration::from_nanos(v.max(0) as u64);
                    bts = r;
                }
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

// PORTED(msgp): BucketReplicationStat (Go: map of 14; `Latency` is inlined by the generator as a map of 1
// (`UploadHistogram`); `lt`/`st` are pointers written as nil when absent).
impl BucketReplicationStat {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 14);
        o = msgp::AppendString(o, "ReplicatedSize");
        o = msgp::AppendInt64(o, z.ReplicatedSize);
        o = msgp::AppendString(o, "ReplicaSize");
        o = msgp::AppendInt64(o, z.ReplicaSize);
        o = msgp::AppendString(o, "FailStats");
        o = msgp::Wrap(z.FailStats.MarshalMsg(o), &["FailStats"])?;
        o = msgp::AppendString(o, "Failed");
        o = msgp::Wrap(z.Failed.MarshalMsg(o), &["Failed"])?;
        o = msgp::AppendString(o, "ReplicatedCount");
        o = msgp::AppendInt64(o, z.ReplicatedCount);
        o = msgp::AppendString(o, "Latency");
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "UploadHistogram");
        o = msgp::Wrap(z.Latency.UploadHistogram.MarshalMsg(o), &["Latency", "UploadHistogram"])?;
        o = msgp::AppendString(o, "BandWidthLimitInBytesPerSecond");
        o = msgp::AppendInt64(o, z.BandWidthLimitInBytesPerSecond);
        o = msgp::AppendString(o, "CurrentBandwidthInBytesPerSecond");
        o = msgp::AppendFloat64(o, z.CurrentBandwidthInBytesPerSecond);
        o = msgp::AppendString(o, "lt");
        o = msgp::Wrap(z.XferRateLrg.MarshalMsg(o), &["XferRateLrg"])?;
        o = msgp::AppendString(o, "st");
        o = msgp::Wrap(z.XferRateSml.MarshalMsg(o), &["XferRateSml"])?;
        o = msgp::AppendString(o, "PendingSize");
        o = msgp::AppendInt64(o, z.PendingSize);
        o = msgp::AppendString(o, "FailedSize");
        o = msgp::AppendInt64(o, z.FailedSize);
        o = msgp::AppendString(o, "PendingCount");
        o = msgp::AppendInt64(o, z.PendingCount);
        o = msgp::AppendString(o, "FailedCount");
        o = msgp::AppendInt64(o, z.FailedCount);
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "ReplicatedSize" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ReplicatedSize"])?;
                    z.ReplicatedSize = v;
                    bts = r;
                }
                "ReplicaSize" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ReplicaSize"])?;
                    z.ReplicaSize = v;
                    bts = r;
                }
                "FailStats" => bts = msgp::Wrap(z.FailStats.UnmarshalMsg(bts), &["FailStats"])?,
                "Failed" => bts = msgp::Wrap(z.Failed.UnmarshalMsg(bts), &["Failed"])?,
                "ReplicatedCount" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ReplicatedCount"])?;
                    z.ReplicatedCount = v;
                    bts = r;
                }
                "Latency" => {
                    let (mut m, mut r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["Latency"])?;
                    while m > 0 {
                        m -= 1;
                        let (f2, r2) = msgp::Wrap(msgp::ReadMapKeyZC(r), &["Latency"])?;
                        r = r2;
                        match msgp::UnsafeString(f2) {
                            "UploadHistogram" => r = msgp::Wrap(z.Latency.UploadHistogram.UnmarshalMsg(r), &["Latency", "UploadHistogram"])?,
                            _ => r = msgp::Wrap(msgp::Skip(r), &["Latency"])?,
                        }
                    }
                    bts = r;
                }
                "BandWidthLimitInBytesPerSecond" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["BandWidthLimitInBytesPerSecond"])?;
                    z.BandWidthLimitInBytesPerSecond = v;
                    bts = r;
                }
                "CurrentBandwidthInBytesPerSecond" => {
                    let (v, r) = msgp::Wrap(msgp::ReadFloat64Bytes(bts), &["CurrentBandwidthInBytesPerSecond"])?;
                    z.CurrentBandwidthInBytesPerSecond = v;
                    bts = r;
                }
                "lt" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::Wrap(msgp::ReadNilBytes(bts), &[])?;
                        *z.XferRateLrg = XferStats::default();
                    } else {
                        bts = msgp::Wrap(z.XferRateLrg.UnmarshalMsg(bts), &["XferRateLrg"])?;
                    }
                }
                "st" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::Wrap(msgp::ReadNilBytes(bts), &[])?;
                        *z.XferRateSml = XferStats::default();
                    } else {
                        bts = msgp::Wrap(z.XferRateSml.UnmarshalMsg(bts), &["XferRateSml"])?;
                    }
                }
                "PendingSize" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["PendingSize"])?;
                    z.PendingSize = v;
                    bts = r;
                }
                "FailedSize" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["FailedSize"])?;
                    z.FailedSize = v;
                    bts = r;
                }
                "PendingCount" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["PendingCount"])?;
                    z.PendingCount = v;
                    bts = r;
                }
                "FailedCount" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["FailedCount"])?;
                    z.FailedCount = v;
                    bts = r;
                }
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

// PORTED(msgp): BucketReplicationStats (Go: map of 11; `Stats` is map[string]*BucketReplicationStat, a nil
// entry is dropped on decode because the Rust map holds values).
impl BucketReplicationStats {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 11);
        o = msgp::AppendString(o, "Stats");
        o = msgp::AppendMapHeader(o, z.Stats.len() as u32);
        for (k, v) in z.Stats.iter() {
            o = msgp::AppendString(o, k);
            o = msgp::Wrap(v.MarshalMsg(o), &["Stats", k])?;
        }
        o = msgp::AppendString(o, "ReplicatedSize");
        o = msgp::AppendInt64(o, z.ReplicatedSize);
        o = msgp::AppendString(o, "ReplicaSize");
        o = msgp::AppendInt64(o, z.ReplicaSize);
        o = msgp::AppendString(o, "Failed");
        o = msgp::Wrap(z.Failed.MarshalMsg(o), &["Failed"])?;
        o = msgp::AppendString(o, "ReplicatedCount");
        o = msgp::AppendInt64(o, z.ReplicatedCount);
        o = msgp::AppendString(o, "ReplicaCount");
        o = msgp::AppendInt64(o, z.ReplicaCount);
        o = msgp::AppendString(o, "QStat");
        o = msgp::Wrap(z.QStat.MarshalMsg(o), &["QStat"])?;
        o = msgp::AppendString(o, "PendingSize");
        o = msgp::AppendInt64(o, z.PendingSize);
        o = msgp::AppendString(o, "FailedSize");
        o = msgp::AppendInt64(o, z.FailedSize);
        o = msgp::AppendString(o, "PendingCount");
        o = msgp::AppendInt64(o, z.PendingCount);
        o = msgp::AppendString(o, "FailedCount");
        o = msgp::AppendInt64(o, z.FailedCount);
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Stats" => {
                    let (mut m, mut r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["Stats"])?;
                    z.Stats.clear();
                    while m > 0 {
                        m -= 1;
                        let (k, r2) = msgp::Wrap(msgp::ReadStringBytes(r), &["Stats"])?;
                        r = r2;
                        if msgp::IsNil(r) {
                            r = msgp::Wrap(msgp::ReadNilBytes(r), &["Stats", &k])?;
                            continue;
                        }
                        let mut v = BucketReplicationStat::default();
                        r = msgp::Wrap(v.UnmarshalMsg(r), &["Stats", &k])?;
                        z.Stats.insert(k, v);
                    }
                    bts = r;
                }
                "ReplicatedSize" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ReplicatedSize"])?;
                    z.ReplicatedSize = v;
                    bts = r;
                }
                "ReplicaSize" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ReplicaSize"])?;
                    z.ReplicaSize = v;
                    bts = r;
                }
                "Failed" => bts = msgp::Wrap(z.Failed.UnmarshalMsg(bts), &["Failed"])?,
                "ReplicatedCount" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ReplicatedCount"])?;
                    z.ReplicatedCount = v;
                    bts = r;
                }
                "ReplicaCount" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ReplicaCount"])?;
                    z.ReplicaCount = v;
                    bts = r;
                }
                "QStat" => bts = msgp::Wrap(z.QStat.UnmarshalMsg(bts), &["QStat"])?,
                "PendingSize" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["PendingSize"])?;
                    z.PendingSize = v;
                    bts = r;
                }
                "FailedSize" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["FailedSize"])?;
                    z.FailedSize = v;
                    bts = r;
                }
                "PendingCount" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["PendingCount"])?;
                    z.PendingCount = v;
                    bts = r;
                }
                "FailedCount" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["FailedCount"])?;
                    z.FailedCount = v;
                    bts = r;
                }
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

// PORTED(msgp): BucketStats (Go: map of 4; `QueueStats` is inlined by the generator as the map of 2
// {Nodes, Uptime} that ReplicationQueueStats itself writes).
impl BucketStats {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 4);
        o = msgp::AppendString(o, "Uptime");
        o = msgp::AppendInt64(o, z.Uptime);
        o = msgp::AppendString(o, "ReplicationStats");
        o = msgp::Wrap(z.ReplicationStats.MarshalMsg(o), &["ReplicationStats"])?;
        o = msgp::AppendString(o, "QueueStats");
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "Nodes");
        o = msgp::AppendArrayHeader(o, z.QueueStats.Nodes.len() as u32);
        for (i, nd) in z.QueueStats.Nodes.iter().enumerate() {
            o = msgp::Wrap(nd.MarshalMsg(o), &["QueueStats", "Nodes", &i.to_string()])?;
        }
        o = msgp::AppendString(o, "Uptime");
        o = msgp::AppendInt64(o, z.QueueStats.Uptime);
        o = msgp::AppendString(o, "ProxyStats");
        o = msgp::Wrap(z.ProxyStats.MarshalMsg(o), &["ProxyStats"])?;
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Uptime" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Uptime"])?;
                    z.Uptime = v;
                    bts = r;
                }
                "ReplicationStats" => bts = msgp::Wrap(z.ReplicationStats.UnmarshalMsg(bts), &["ReplicationStats"])?,
                "QueueStats" => bts = msgp::Wrap(z.QueueStats.UnmarshalMsg(bts), &["QueueStats"])?,
                "ProxyStats" => bts = msgp::Wrap(z.ProxyStats.UnmarshalMsg(bts), &["ProxyStats"])?,
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

// PORTED(msgp): BucketStatsMap (Go: map of 2, Stats map[string]BucketStats, Timestamp time.Time)
impl BucketStatsMap {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "Stats");
        o = msgp::AppendMapHeader(o, z.Stats.len() as u32);
        for (k, v) in z.Stats.iter() {
            o = msgp::AppendString(o, k);
            o = msgp::Wrap(v.MarshalMsg(o), &["Stats", k])?;
        }
        o = msgp::AppendString(o, "Timestamp");
        o = msgp::AppendGoTime(o, z.Timestamp);
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Stats" => {
                    let (mut m, mut r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["Stats"])?;
                    z.Stats.clear();
                    while m > 0 {
                        m -= 1;
                        let (k, r2) = msgp::Wrap(msgp::ReadStringBytes(r), &["Stats"])?;
                        let mut v = BucketStats::default();
                        r = msgp::Wrap(v.UnmarshalMsg(r2), &["Stats", &k])?;
                        z.Stats.insert(k, v);
                    }
                    bts = r;
                }
                "Timestamp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["Timestamp"])?;
                    z.Timestamp = v;
                    bts = r;
                }
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

// PORTED(msgp): RMetricName is a Go string type; the Rust alias of String cannot carry methods, so the codec
// is a pair of free functions.
pub fn RMetricName_MarshalMsg(z: &RMetricName, b: Vec<u8>) -> Result<Vec<u8>> {
    Ok(msgp::AppendString(b, z))
}

pub fn RMetricName_UnmarshalMsg<'a>(z: &mut RMetricName, bts: &'a [u8]) -> Result<&'a [u8]> {
    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &[])?;
    *z = v;
    Ok(r)
}
