//! PORT OF go-src/cmd/site-replication-metrics_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl SRStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 8);
        o = msgp::append_string(o, "ReplicatedSize");
        o = msgp::append_int64(o, (*(&z.replicated_size)) as i64);
        o = msgp::append_string(o, "Failed");
        o = msgp::wrap(z.failed.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "ReplicatedCount");
        o = msgp::append_int64(o, (*(&z.replicated_count)) as i64);
        o = msgp::append_string(o, "Latency");
        o = msgp::wrap(z.latency.marshal_msg(o), &[])?;
        o = msgp::append_string(o, "lt");
        match z.xfer_rate_lrg.as_ref() {
            None => { o = msgp::append_nil(o); }
            Some(zv1) => {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
            }
        }
        o = msgp::append_string(o, "st");
        match z.xfer_rate_sml.as_ref() {
            None => { o = msgp::append_nil(o); }
            Some(zv2) => {
            o = msgp::wrap(zv2.marshal_msg(o), &[])?;
            }
        }
        o = msgp::append_string(o, "Endpoint");
        o = msgp::append_string(o, &z.endpoint);
        o = msgp::append_string(o, "Secure");
        o = msgp::append_bool(o, *(&z.secure));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "ReplicatedSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["ReplicatedSize"])?;
                    z.replicated_size = v as _;
                    bts = r;
                }
                "Failed" => {
                    bts = msgp::wrap(z.failed.unmarshal_msg(bts), &["Failed"])?;
                }
                "ReplicatedCount" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["ReplicatedCount"])?;
                    z.replicated_count = v as _;
                    bts = r;
                }
                "Latency" => {
                    bts = msgp::wrap(z.latency.unmarshal_msg(bts), &["Latency"])?;
                }
                "lt" => {
                    if msgp::is_nil(bts) {
                        bts = msgp::read_nil_bytes(bts)?;
                        z.xfer_rate_lrg = None;
                    } else {
                        let mut zv3 = msgp::opt_default(&z.xfer_rate_lrg);
                        bts = msgp::wrap(zv3.unmarshal_msg(bts), &["XferRateLrg"])?;
                        z.xfer_rate_lrg = Some(zv3);
                    }
                }
                "st" => {
                    if msgp::is_nil(bts) {
                        bts = msgp::read_nil_bytes(bts)?;
                        z.xfer_rate_sml = None;
                    } else {
                        let mut zv4 = msgp::opt_default(&z.xfer_rate_sml);
                        bts = msgp::wrap(zv4.unmarshal_msg(bts), &["XferRateSml"])?;
                        z.xfer_rate_sml = Some(zv4);
                    }
                }
                "Endpoint" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Endpoint"])?;
                    z.endpoint = v.into();
                    bts = r;
                }
                "Secure" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bts), &["Secure"])?;
                    z.secure = v;
                    bts = r;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

// MANUAL(msgp_gen): SRMetric: external type admin_types.LatencyStat (codec lives in a library not present in go-src)
// MANUAL(msgp_gen): SRStats: map with Rust type Arc<PLRwLock<HashMap<String, SRStatus>>>
// MANUAL(msgp_gen): SRMetricsSummary: embeds manual type SRMetric

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): SRMetric (Go: map of 9; the generator does not write XferStats). Latency and Failed are
// admin_types types: see the UNVERIFIED note on admin_types::LatencyStat / admin_types::TimedErrStats in bucket_stats_gen.rs.
impl SRMetric {
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 9);
        o = msgp::append_string(o, "DeploymentID");
        o = msgp::append_string(o, &z.deployment_id);
        o = msgp::append_string(o, "Endpoint");
        o = msgp::append_string(o, &z.endpoint);
        o = msgp::append_string(o, "TotalDowntime");
        o = msgp::append_duration(o, z.total_downtime.as_nanos() as i64);
        o = msgp::append_string(o, "LastOnline");
        o = msgp::append_go_time(o, z.last_online);
        o = msgp::append_string(o, "Online");
        o = msgp::append_bool(o, z.online);
        o = msgp::append_string(o, "Latency");
        o = msgp::wrap(z.latency.marshal_msg(o), &["Latency"])?;
        o = msgp::append_string(o, "ReplicatedSize");
        o = msgp::append_int64(o, z.replicated_size);
        o = msgp::append_string(o, "ReplicatedCount");
        o = msgp::append_int64(o, z.replicated_count);
        o = msgp::append_string(o, "Failed");
        o = msgp::wrap(z.failed.marshal_msg(o), &["Failed"])?;
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "DeploymentID" => (z.deployment_id, bts) = msgp::wrap(msgp::read_string_bytes(bts), &["DeploymentID"])?,
                "Endpoint" => (z.endpoint, bts) = msgp::wrap(msgp::read_string_bytes(bts), &["Endpoint"])?,
                "TotalDowntime" => {
                    let (v, r) = msgp::wrap(msgp::read_duration_bytes(bts), &["TotalDowntime"])?;
                    z.total_downtime = std::time::Duration::from_nanos(v.max(0) as u64);
                    bts = r;
                }
                "LastOnline" => (z.last_online, bts) = msgp::wrap(msgp::read_go_time_bytes(bts), &["LastOnline"])?,
                "Online" => (z.online, bts) = msgp::wrap(msgp::read_bool_bytes(bts), &["Online"])?,
                "Latency" => bts = msgp::wrap(z.latency.unmarshal_msg(bts), &["Latency"])?,
                "ReplicatedSize" => (z.replicated_size, bts) = msgp::wrap(msgp::read_int64_bytes(bts), &["ReplicatedSize"])?,
                "ReplicatedCount" => (z.replicated_count, bts) = msgp::wrap(msgp::read_int64_bytes(bts), &["ReplicatedCount"])?,
                "Failed" => bts = msgp::wrap(z.failed.unmarshal_msg(bts), &["Failed"])?,
                _ => bts = msgp::wrap(msgp::skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

// PORTED(msgp): SRMetricsSummary (Go: map of 7)
impl SRMetricsSummary {
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::append_map_header(o, 7);
        o = msgp::append_string(o, "ActiveWorkers");
        o = msgp::wrap(z.active_workers.marshal_msg(o), &["ActiveWorkers"])?;
        o = msgp::append_string(o, "ReplicaSize");
        o = msgp::append_int64(o, z.replica_size);
        o = msgp::append_string(o, "ReplicaCount");
        o = msgp::append_int64(o, z.replica_count);
        o = msgp::append_string(o, "Queued");
        o = msgp::wrap(z.queued.marshal_msg(o), &["Queued"])?;
        o = msgp::append_string(o, "Proxied");
        o = msgp::wrap(z.proxied.marshal_msg(o), &["Proxied"])?;
        o = msgp::append_string(o, "Metrics");
        o = msgp::append_map_header(o, z.metrics.len() as u32);
        for (k, v) in z.metrics.iter() {
            o = msgp::append_string(o, k);
            o = msgp::wrap(v.marshal_msg(o), &["Metrics", k])?;
        }
        o = msgp::append_string(o, "Uptime");
        o = msgp::append_int64(o, z.uptime);
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "ActiveWorkers" => bts = msgp::wrap(z.active_workers.unmarshal_msg(bts), &["ActiveWorkers"])?,
                "ReplicaSize" => (z.replica_size, bts) = msgp::wrap(msgp::read_int64_bytes(bts), &["ReplicaSize"])?,
                "ReplicaCount" => (z.replica_count, bts) = msgp::wrap(msgp::read_int64_bytes(bts), &["ReplicaCount"])?,
                "Queued" => bts = msgp::wrap(z.queued.unmarshal_msg(bts), &["Queued"])?,
                "Proxied" => bts = msgp::wrap(z.proxied.unmarshal_msg(bts), &["Proxied"])?,
                "Metrics" => {
                    let (mut m, mut r) = msgp::wrap(msgp::read_map_header_bytes(bts), &["Metrics"])?;
                    z.metrics.clear();
                    while m > 0 {
                        m -= 1;
                        let (k, r2) = msgp::wrap(msgp::read_string_bytes(r), &["Metrics"])?;
                        let mut v = SRMetric::default();
                        r = msgp::wrap(v.unmarshal_msg(r2), &["Metrics", &k])?;
                        z.metrics.insert(k, v);
                    }
                    bts = r;
                }
                "Uptime" => (z.uptime, bts) = msgp::wrap(msgp::read_int64_bytes(bts), &["Uptime"])?,
                _ => bts = msgp::wrap(msgp::skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}

// PORTED(msgp): SRStats (Go: map of 3; M is map[string]*SRStatus: a nil entry is dropped on decode). The Rust
// struct keeps the shared fields behind Arc handles, so both directions go through them; the unexported
// ticker and lock are not part of the wire form.
impl SRStats {
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::append_map_header(o, 3);
        o = msgp::append_string(o, "ReplicaSize");
        o = msgp::append_int64(o, self.replica_size.load(std::sync::atomic::Ordering::SeqCst));
        o = msgp::append_string(o, "ReplicaCount");
        o = msgp::append_int64(o, self.replica_count.load(std::sync::atomic::Ordering::SeqCst));
        o = msgp::append_string(o, "M");
        let m = self.m.read();
        o = msgp::append_map_header(o, m.len() as u32);
        for (k, v) in m.iter() {
            o = msgp::append_string(o, k);
            o = msgp::wrap(v.marshal_msg(o), &["M", k])?;
        }
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (mut n, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "ReplicaSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["ReplicaSize"])?;
                    self.replica_size.store(v, std::sync::atomic::Ordering::SeqCst);
                    bts = r;
                }
                "ReplicaCount" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["ReplicaCount"])?;
                    self.replica_count.store(v, std::sync::atomic::Ordering::SeqCst);
                    bts = r;
                }
                "M" => {
                    let (mut m, mut r) = msgp::wrap(msgp::read_map_header_bytes(bts), &["M"])?;
                    let mut out: HashMap<String, SRStatus> = HashMap::new();
                    while m > 0 {
                        m -= 1;
                        let (k, r2) = msgp::wrap(msgp::read_string_bytes(r), &["M"])?;
                        r = r2;
                        if msgp::is_nil(r) {
                            r = msgp::wrap(msgp::read_nil_bytes(r), &["M", &k])?;
                            continue;
                        }
                        let mut v = SRStatus::default();
                        r = msgp::wrap(v.unmarshal_msg(r), &["M", &k])?;
                        out.insert(k, v);
                    }
                    *self.m.write() = out;
                    bts = r;
                }
                _ => bts = msgp::wrap(msgp::skip(bts), &[])?,
            }
        }
        Ok(bts)
    }
}
