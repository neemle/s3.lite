//! PORT OF go-src/cmd/site-replication-metrics_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl SRStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "ReplicatedSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicatedSize"])?;
                    z.replicated_size = v as _;
                    bytes = r;
                }
                "Failed" => {
                    bytes = msgp::wrap(z.failed.unmarshal_msg(bytes), &["Failed"])?;
                }
                "ReplicatedCount" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicatedCount"])?;
                    z.replicated_count = v as _;
                    bytes = r;
                }
                "Latency" => {
                    bytes = msgp::wrap(z.latency.unmarshal_msg(bytes), &["Latency"])?;
                }
                "lt" => {
                    if msgp::is_nil(bytes) {
                        bytes = msgp::read_nil_bytes(bytes)?;
                        z.xfer_rate_lrg = None;
                    } else {
                        let mut zv3 = msgp::opt_default(&z.xfer_rate_lrg);
                        bytes = msgp::wrap(zv3.unmarshal_msg(bytes), &["XferRateLrg"])?;
                        z.xfer_rate_lrg = Some(zv3);
                    }
                }
                "st" => {
                    if msgp::is_nil(bytes) {
                        bytes = msgp::read_nil_bytes(bytes)?;
                        z.xfer_rate_sml = None;
                    } else {
                        let mut zv4 = msgp::opt_default(&z.xfer_rate_sml);
                        bytes = msgp::wrap(zv4.unmarshal_msg(bytes), &["XferRateSml"])?;
                        z.xfer_rate_sml = Some(zv4);
                    }
                }
                "Endpoint" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Endpoint"])?;
                    z.endpoint = v.into();
                    bytes = r;
                }
                "Secure" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Secure"])?;
                    z.secure = v;
                    bytes = r;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

// MANUAL(msgp_gen): SRMetric: external type admin_types.LatencyStat (codec lives in a library not present in go-src)
// MANUAL(msgp_gen): SRStats: map with Rust type Arc<PLRwLock<HashMap<String, SRStatus>>>
// MANUAL(msgp_gen): SRMetricsSummary: embeds manual type SRMetric

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file; bodies are 1:1 from the Go *_gen.go) =====

// PORTED(msgp): SRMetric (Go: map of 9; the generator does not write XferStats). Latency and Failed are
// admin_types types: see the UNVERIFIED note on admin_types::LatencyStat / admin_types::TimedErrStats in bucket_stats_gen.rs.
impl SRMetric {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "DeploymentID" => (z.deployment_id, bytes) = msgp::wrap(msgp::read_string_bytes(bytes), &["DeploymentID"])?,
                "Endpoint" => (z.endpoint, bytes) = msgp::wrap(msgp::read_string_bytes(bytes), &["Endpoint"])?,
                "TotalDowntime" => {
                    let (v, r) = msgp::wrap(msgp::read_duration_bytes(bytes), &["TotalDowntime"])?;
                    z.total_downtime = std::time::Duration::from_nanos(v.max(0) as u64);
                    bytes = r;
                }
                "LastOnline" => (z.last_online, bytes) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["LastOnline"])?,
                "Online" => (z.online, bytes) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Online"])?,
                "Latency" => bytes = msgp::wrap(z.latency.unmarshal_msg(bytes), &["Latency"])?,
                "ReplicatedSize" => (z.replicated_size, bytes) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicatedSize"])?,
                "ReplicatedCount" => (z.replicated_count, bytes) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicatedCount"])?,
                "Failed" => bytes = msgp::wrap(z.failed.unmarshal_msg(bytes), &["Failed"])?,
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}

// PORTED(msgp): SRMetricsSummary (Go: map of 7)
impl SRMetricsSummary {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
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

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "ActiveWorkers" => bytes = msgp::wrap(z.active_workers.unmarshal_msg(bytes), &["ActiveWorkers"])?,
                "ReplicaSize" => (z.replica_size, bytes) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicaSize"])?,
                "ReplicaCount" => (z.replica_count, bytes) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicaCount"])?,
                "Queued" => bytes = msgp::wrap(z.queued.unmarshal_msg(bytes), &["Queued"])?,
                "Proxied" => bytes = msgp::wrap(z.proxied.unmarshal_msg(bytes), &["Proxied"])?,
                "Metrics" => {
                    let (mut m, mut r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["Metrics"])?;
                    z.metrics.clear();
                    while m > 0 {
                        m -= 1;
                        let (k, r2) = msgp::wrap(msgp::read_string_bytes(r), &["Metrics"])?;
                        let mut v = SRMetric::default();
                        r = msgp::wrap(v.unmarshal_msg(r2), &["Metrics", &k])?;
                        z.metrics.insert(k, v);
                    }
                    bytes = r;
                }
                "Uptime" => (z.uptime, bytes) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Uptime"])?,
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}

// PORTED(msgp): SRStats (Go: map of 3; M is map[string]*SRStatus: a nil entry is dropped on decode). The Rust
// struct keeps the shared fields behind Arc handles, so both directions go through them; the unexported
// ticker and lock are not part of the wire form.
impl SRStats {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = bytes;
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

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "ReplicaSize" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicaSize"])?;
                    self.replica_size.store(v, std::sync::atomic::Ordering::SeqCst);
                    bytes = r;
                }
                "ReplicaCount" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicaCount"])?;
                    self.replica_count.store(v, std::sync::atomic::Ordering::SeqCst);
                    bytes = r;
                }
                "M" => {
                    let (mut m, mut r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["M"])?;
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
                    bytes = r;
                }
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}
