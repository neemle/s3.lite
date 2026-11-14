//! PORT OF go-src/cmd/site-replication-metrics_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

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

impl SRStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 8);
        o = msgp::AppendString(o, "ReplicatedSize");
        o = msgp::AppendInt64(o, (*(&z.ReplicatedSize)) as i64);
        o = msgp::AppendString(o, "Failed");
        o = msgp::Wrap((&z.Failed).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "ReplicatedCount");
        o = msgp::AppendInt64(o, (*(&z.ReplicatedCount)) as i64);
        o = msgp::AppendString(o, "Latency");
        o = msgp::Wrap((&z.Latency).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "lt");
        match (&z.XferRateLrg).as_ref() {
            None => { o = msgp::AppendNil(o); }
            Some(zv1) => {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
            }
        }
        o = msgp::AppendString(o, "st");
        match (&z.XferRateSml).as_ref() {
            None => { o = msgp::AppendNil(o); }
            Some(zv2) => {
            o = msgp::Wrap(zv2.MarshalMsg(o), &[])?;
            }
        }
        o = msgp::AppendString(o, "Endpoint");
        o = msgp::AppendString(o, (&z.Endpoint));
        o = msgp::AppendString(o, "Secure");
        o = msgp::AppendBool(o, *(&z.Secure));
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
                "ReplicatedSize" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ReplicatedSize"])?;
                    z.ReplicatedSize = v as _;
                    bts = r;
                }
                "Failed" => {
                    bts = msgp::Wrap(z.Failed.UnmarshalMsg(bts), &["Failed"])?;
                }
                "ReplicatedCount" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ReplicatedCount"])?;
                    z.ReplicatedCount = v as _;
                    bts = r;
                }
                "Latency" => {
                    bts = msgp::Wrap(z.Latency.UnmarshalMsg(bts), &["Latency"])?;
                }
                "lt" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.XferRateLrg = None;
                    } else {
                        let mut zv3 = msgp::opt_default(&z.XferRateLrg);
                        bts = msgp::Wrap(zv3.UnmarshalMsg(bts), &["XferRateLrg"])?;
                        z.XferRateLrg = Some(zv3);
                    }
                }
                "st" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.XferRateSml = None;
                    } else {
                        let mut zv4 = msgp::opt_default(&z.XferRateSml);
                        bts = msgp::Wrap(zv4.UnmarshalMsg(bts), &["XferRateSml"])?;
                        z.XferRateSml = Some(zv4);
                    }
                }
                "Endpoint" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Endpoint"])?;
                    z.Endpoint = v.into();
                    bts = r;
                }
                "Secure" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Secure"])?;
                    z.Secure = v;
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

// MANUAL(msgp_gen): SRMetric: external type madmin.LatencyStat (codec lives in a library not present in go-src)
// MANUAL(msgp_gen): SRStats: map with Rust type Arc<PLRwLock<HashMap<String, SRStatus>>>
// MANUAL(msgp_gen): SRMetricsSummary: embeds manual type SRMetric

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): SRMetric (Go: map of 9; the generator does not write XferStats). Latency and Failed are
// madmin types: see the UNVERIFIED note on madmin::LatencyStat / madmin::TimedErrStats in bucket_stats_gen.rs.
impl SRMetric {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 9);
        o = msgp::AppendString(o, "DeploymentID");
        o = msgp::AppendString(o, &z.DeploymentID);
        o = msgp::AppendString(o, "Endpoint");
        o = msgp::AppendString(o, &z.Endpoint);
        o = msgp::AppendString(o, "TotalDowntime");
        o = msgp::AppendDuration(o, z.TotalDowntime.as_nanos() as i64);
        o = msgp::AppendString(o, "LastOnline");
        o = msgp::AppendGoTime(o, z.LastOnline);
        o = msgp::AppendString(o, "Online");
        o = msgp::AppendBool(o, z.Online);
        o = msgp::AppendString(o, "Latency");
        o = msgp::Wrap(z.Latency.MarshalMsg(o), &["Latency"])?;
        o = msgp::AppendString(o, "ReplicatedSize");
        o = msgp::AppendInt64(o, z.ReplicatedSize);
        o = msgp::AppendString(o, "ReplicatedCount");
        o = msgp::AppendInt64(o, z.ReplicatedCount);
        o = msgp::AppendString(o, "Failed");
        o = msgp::Wrap(z.Failed.MarshalMsg(o), &["Failed"])?;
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
                "DeploymentID" => (z.DeploymentID, bts) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DeploymentID"])?,
                "Endpoint" => (z.Endpoint, bts) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Endpoint"])?,
                "TotalDowntime" => {
                    let (v, r) = msgp::Wrap(msgp::ReadDurationBytes(bts), &["TotalDowntime"])?;
                    z.TotalDowntime = std::time::Duration::from_nanos(v.max(0) as u64);
                    bts = r;
                }
                "LastOnline" => (z.LastOnline, bts) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["LastOnline"])?,
                "Online" => (z.Online, bts) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Online"])?,
                "Latency" => bts = msgp::Wrap(z.Latency.UnmarshalMsg(bts), &["Latency"])?,
                "ReplicatedSize" => (z.ReplicatedSize, bts) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ReplicatedSize"])?,
                "ReplicatedCount" => (z.ReplicatedCount, bts) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ReplicatedCount"])?,
                "Failed" => bts = msgp::Wrap(z.Failed.UnmarshalMsg(bts), &["Failed"])?,
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

// PORTED(msgp): SRMetricsSummary (Go: map of 7)
impl SRMetricsSummary {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 7);
        o = msgp::AppendString(o, "ActiveWorkers");
        o = msgp::Wrap(z.ActiveWorkers.MarshalMsg(o), &["ActiveWorkers"])?;
        o = msgp::AppendString(o, "ReplicaSize");
        o = msgp::AppendInt64(o, z.ReplicaSize);
        o = msgp::AppendString(o, "ReplicaCount");
        o = msgp::AppendInt64(o, z.ReplicaCount);
        o = msgp::AppendString(o, "Queued");
        o = msgp::Wrap(z.Queued.MarshalMsg(o), &["Queued"])?;
        o = msgp::AppendString(o, "Proxied");
        o = msgp::Wrap(z.Proxied.MarshalMsg(o), &["Proxied"])?;
        o = msgp::AppendString(o, "Metrics");
        o = msgp::AppendMapHeader(o, z.Metrics.len() as u32);
        for (k, v) in z.Metrics.iter() {
            o = msgp::AppendString(o, k);
            o = msgp::Wrap(v.MarshalMsg(o), &["Metrics", k])?;
        }
        o = msgp::AppendString(o, "Uptime");
        o = msgp::AppendInt64(o, z.Uptime);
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
                "ActiveWorkers" => bts = msgp::Wrap(z.ActiveWorkers.UnmarshalMsg(bts), &["ActiveWorkers"])?,
                "ReplicaSize" => (z.ReplicaSize, bts) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ReplicaSize"])?,
                "ReplicaCount" => (z.ReplicaCount, bts) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ReplicaCount"])?,
                "Queued" => bts = msgp::Wrap(z.Queued.UnmarshalMsg(bts), &["Queued"])?,
                "Proxied" => bts = msgp::Wrap(z.Proxied.UnmarshalMsg(bts), &["Proxied"])?,
                "Metrics" => {
                    let (mut m, mut r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["Metrics"])?;
                    z.Metrics.clear();
                    while m > 0 {
                        m -= 1;
                        let (k, r2) = msgp::Wrap(msgp::ReadStringBytes(r), &["Metrics"])?;
                        let mut v = SRMetric::default();
                        r = msgp::Wrap(v.UnmarshalMsg(r2), &["Metrics", &k])?;
                        z.Metrics.insert(k, v);
                    }
                    bts = r;
                }
                "Uptime" => (z.Uptime, bts) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Uptime"])?,
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

// PORTED(msgp): SRStats (Go: map of 3; M is map[string]*SRStatus: a nil entry is dropped on decode). The Rust
// struct keeps the shared fields behind Arc handles, so both directions go through them; the unexported
// ticker and lock are not part of the wire form.
impl SRStats {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "ReplicaSize");
        o = msgp::AppendInt64(o, self.ReplicaSize.load(std::sync::atomic::Ordering::SeqCst));
        o = msgp::AppendString(o, "ReplicaCount");
        o = msgp::AppendInt64(o, self.ReplicaCount.load(std::sync::atomic::Ordering::SeqCst));
        o = msgp::AppendString(o, "M");
        let m = self.M.read();
        o = msgp::AppendMapHeader(o, m.len() as u32);
        for (k, v) in m.iter() {
            o = msgp::AppendString(o, k);
            o = msgp::Wrap(v.MarshalMsg(o), &["M", k])?;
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
                "ReplicaSize" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ReplicaSize"])?;
                    self.ReplicaSize.store(v, std::sync::atomic::Ordering::SeqCst);
                    bts = r;
                }
                "ReplicaCount" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ReplicaCount"])?;
                    self.ReplicaCount.store(v, std::sync::atomic::Ordering::SeqCst);
                    bts = r;
                }
                "M" => {
                    let (mut m, mut r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["M"])?;
                    let mut out: HashMap<String, SRStatus> = HashMap::new();
                    while m > 0 {
                        m -= 1;
                        let (k, r2) = msgp::Wrap(msgp::ReadStringBytes(r), &["M"])?;
                        r = r2;
                        if msgp::IsNil(r) {
                            r = msgp::Wrap(msgp::ReadNilBytes(r), &["M", &k])?;
                            continue;
                        }
                        let mut v = SRStatus::default();
                        r = msgp::Wrap(v.UnmarshalMsg(r), &["M", &k])?;
                        out.insert(k, v);
                    }
                    *self.M.write() = out;
                    bts = r;
                }
                _ => bts = msgp::Wrap(msgp::Skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}
