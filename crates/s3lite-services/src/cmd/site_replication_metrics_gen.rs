//! PORT OF go-src/cmd/site-replication-metrics_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

/// Reads an optional transfer statistic: nil clears it.
fn unmarshal_optional_xfer_stats<'a>(bytes: &'a [u8], current: &Option<XferStats>, field: &str) -> Result<(Option<XferStats>, &'a [u8])> {
    if msgp::is_nil(bytes) {
        return Ok((None, msgp::read_nil_bytes(bytes)?));
    }
    let mut stats = msgp::opt_default(current);
    let rest = msgp::wrap(stats.unmarshal_msg(bytes), &[field])?;
    Ok((Some(stats), rest))
}

fn marshal_optional_xfer_stats(out: Vec<u8>, stats: Option<&XferStats>) -> Result<Vec<u8>> {
    match stats {
        None => Ok(msgp::append_nil(out)),
        Some(stats) => msgp::wrap(stats.marshal_msg(out), &[]),
    }
}

impl SRStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut out = bytes;
        out = msgp::append_map_header(out, 8);
        out = msgp::append_string(out, "ReplicatedSize");
        out = msgp::append_int64(out, (*(&z.replicated_size)) as i64);
        out = msgp::append_string(out, "Failed");
        out = msgp::wrap(z.failed.marshal_msg(out), &[])?;
        out = msgp::append_string(out, "ReplicatedCount");
        out = msgp::append_int64(out, (*(&z.replicated_count)) as i64);
        out = msgp::append_string(out, "Latency");
        out = msgp::wrap(z.latency.marshal_msg(out), &[])?;
        out = msgp::append_string(out, "lt");
        out = marshal_optional_xfer_stats(out, z.xfer_rate_lrg.as_ref())?;
        out = msgp::append_string(out, "st");
        out = marshal_optional_xfer_stats(out, z.xfer_rate_sml.as_ref())?;
        out = msgp::append_string(out, "Endpoint");
        out = msgp::append_string(out, &z.endpoint);
        out = msgp::append_string(out, "Secure");
        out = msgp::append_bool(out, *(&z.secure));
        Ok(out)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut field_count, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while field_count > 0 {
            field_count -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "ReplicatedSize" => (z.replicated_size, bytes) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicatedSize"])?,
                "Failed" => bytes = msgp::wrap(z.failed.unmarshal_msg(bytes), &["Failed"])?,
                "ReplicatedCount" => (z.replicated_count, bytes) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicatedCount"])?,
                "Latency" => bytes = msgp::wrap(z.latency.unmarshal_msg(bytes), &["Latency"])?,
                "lt" => (z.xfer_rate_lrg, bytes) = unmarshal_optional_xfer_stats(bytes, &z.xfer_rate_lrg, "XferRateLrg")?,
                "st" => (z.xfer_rate_sml, bytes) = unmarshal_optional_xfer_stats(bytes, &z.xfer_rate_sml, "XferRateSml")?,
                "Endpoint" => {
                    let (endpoint, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["Endpoint"])?;
                    z.endpoint = endpoint.into();
                    bytes = rest;
                }
                "Secure" => (z.secure, bytes) = msgp::wrap(msgp::read_bool_bytes(bytes), &["Secure"])?,
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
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
        let mut out = bytes;
        out = msgp::append_map_header(out, 9);
        out = msgp::append_string(out, "DeploymentID");
        out = msgp::append_string(out, &z.deployment_id);
        out = msgp::append_string(out, "Endpoint");
        out = msgp::append_string(out, &z.endpoint);
        out = msgp::append_string(out, "TotalDowntime");
        out = msgp::append_duration(out, z.total_downtime.as_nanos() as i64);
        out = msgp::append_string(out, "LastOnline");
        out = msgp::append_go_time(out, z.last_online);
        out = msgp::append_string(out, "Online");
        out = msgp::append_bool(out, z.online);
        out = msgp::append_string(out, "Latency");
        out = msgp::wrap(z.latency.marshal_msg(out), &["Latency"])?;
        out = msgp::append_string(out, "ReplicatedSize");
        out = msgp::append_int64(out, z.replicated_size);
        out = msgp::append_string(out, "ReplicatedCount");
        out = msgp::append_int64(out, z.replicated_count);
        out = msgp::append_string(out, "Failed");
        out = msgp::wrap(z.failed.marshal_msg(out), &["Failed"])?;
        Ok(out)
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
                    let (nanos, rest) = msgp::wrap(msgp::read_duration_bytes(bytes), &["TotalDowntime"])?;
                    z.total_downtime = std::time::Duration::from_nanos(nanos.max(0) as u64);
                    bytes = rest;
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
        let mut out = bytes;
        out = msgp::append_map_header(out, 7);
        out = msgp::append_string(out, "ActiveWorkers");
        out = msgp::wrap(z.active_workers.marshal_msg(out), &["ActiveWorkers"])?;
        out = msgp::append_string(out, "ReplicaSize");
        out = msgp::append_int64(out, z.replica_size);
        out = msgp::append_string(out, "ReplicaCount");
        out = msgp::append_int64(out, z.replica_count);
        out = msgp::append_string(out, "Queued");
        out = msgp::wrap(z.queued.marshal_msg(out), &["Queued"])?;
        out = msgp::append_string(out, "Proxied");
        out = msgp::wrap(z.proxied.marshal_msg(out), &["Proxied"])?;
        out = msgp::append_string(out, "Metrics");
        out = msgp::append_map_header(out, z.metrics.len() as u32);
        for (k, metric) in z.metrics.iter() {
            out = msgp::append_string(out, k);
            out = msgp::wrap(metric.marshal_msg(out), &["Metrics", k])?;
        }
        out = msgp::append_string(out, "Uptime");
        out = msgp::append_int64(out, z.uptime);
        Ok(out)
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
                "Metrics" => bytes = unmarshal_metrics_into(&mut z.metrics, bytes)?,
                "Uptime" => (z.uptime, bytes) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Uptime"])?,
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}

/// Reads the map of the metrics by deployment id into `metrics`.
fn unmarshal_metrics_into<'a>(metrics: &mut HashMap<String, SRMetric>, bytes: &'a [u8]) -> Result<&'a [u8]> {
    let (mut entry_count, mut rest) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["Metrics"])?;
    metrics.clear();
    while entry_count > 0 {
        entry_count -= 1;
        let (key, after_key) = msgp::wrap(msgp::read_string_bytes(rest), &["Metrics"])?;
        let mut metric = SRMetric::default();
        rest = msgp::wrap(metric.unmarshal_msg(after_key), &["Metrics", &key])?;
        metrics.insert(key, metric);
    }
    Ok(rest)
}

/// Reads the map of the statuses by deployment id; a nil entry is dropped.
fn unmarshal_statuses<'a>(bytes: &'a [u8]) -> Result<(HashMap<String, SRStatus>, &'a [u8])> {
    let (mut entry_count, mut rest) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["M"])?;
    let mut statuses: HashMap<String, SRStatus> = HashMap::new();
    while entry_count > 0 {
        entry_count -= 1;
        let (key, after_key) = msgp::wrap(msgp::read_string_bytes(rest), &["M"])?;
        rest = after_key;
        if msgp::is_nil(rest) {
            rest = msgp::wrap(msgp::read_nil_bytes(rest), &["M", &key])?;
            continue;
        }
        let mut status = SRStatus::default();
        rest = msgp::wrap(status.unmarshal_msg(rest), &["M", &key])?;
        statuses.insert(key, status);
    }
    Ok((statuses, rest))
}

// PORTED(msgp): SRStats (Go: map of 3; M is map[string]*SRStatus: a nil entry is dropped on decode). The Rust
// struct keeps the shared fields behind Arc handles, so both directions go through them; the unexported
// ticker and lock are not part of the wire form.
impl SRStats {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut out = bytes;
        out = msgp::append_map_header(out, 3);
        out = msgp::append_string(out, "ReplicaSize");
        out = msgp::append_int64(out, self.replica_size.load(std::sync::atomic::Ordering::SeqCst));
        out = msgp::append_string(out, "ReplicaCount");
        out = msgp::append_int64(out, self.replica_count.load(std::sync::atomic::Ordering::SeqCst));
        out = msgp::append_string(out, "M");
        let statuses = self.status_by_deployment.read();
        out = msgp::append_map_header(out, statuses.len() as u32);
        for (k, status) in statuses.iter() {
            out = msgp::append_string(out, k);
            out = msgp::wrap(status.marshal_msg(out), &["M", k])?;
        }
        Ok(out)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while n > 0 {
            n -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "ReplicaSize" => {
                    let (size, rest) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicaSize"])?;
                    self.replica_size.store(size, std::sync::atomic::Ordering::SeqCst);
                    bytes = rest;
                }
                "ReplicaCount" => {
                    let (count, rest) = msgp::wrap(msgp::read_int64_bytes(bytes), &["ReplicaCount"])?;
                    self.replica_count.store(count, std::sync::atomic::Ordering::SeqCst);
                    bytes = rest;
                }
                "M" => {
                    let (statuses, rest) = unmarshal_statuses(bytes)?;
                    *self.status_by_deployment.write() = statuses;
                    bytes = rest;
                }
                _ => bytes = msgp::wrap(msgp::skip(bytes), &[])?,
            }
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests;
