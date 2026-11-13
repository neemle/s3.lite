//! PORT OF go-src/cmd/bucket-stats_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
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
