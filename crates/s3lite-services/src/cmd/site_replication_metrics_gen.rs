//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/site-replication-metrics_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl SRMetric {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 9);
        output = msgp::append_string(output, "DeploymentID");
        output = msgp::append_string(output, &self.deployment_id);
        output = msgp::append_string(output, "Endpoint");
        output = msgp::append_string(output, &self.endpoint);
        output = msgp::append_string(output, "TotalDowntime");
        output = msgp::append_duration(output, self.total_downtime.as_nanos() as i64);
        output = msgp::append_string(output, "LastOnline");
        output = msgp::append_go_time(output, self.last_online.clone());
        output = msgp::append_string(output, "Online");
        output = msgp::append_bool(output, self.online);
        output = msgp::append_string(output, "Latency");
        output = self.latency.marshal_msg(output)?;
        output = msgp::append_string(output, "ReplicatedSize");
        output = msgp::append_int64(output, self.replicated_size as i64);
        output = msgp::append_string(output, "ReplicatedCount");
        output = msgp::append_int64(output, self.replicated_count as i64);
        output = msgp::append_string(output, "Failed");
        output = self.failed.marshal_msg(output)?;
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, SR_METRIC_FIELDS)
    }

    fn decode_field_deployment_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.deployment_id, msgp::read_string_bytes), &["DeploymentID"])
    }

    fn decode_field_endpoint<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.endpoint, msgp::read_string_bytes), &["Endpoint"])
    }

    fn decode_field_total_downtime<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total_downtime, msgp::read_duration_bytes), &["TotalDowntime"])
    }

    fn decode_field_last_online<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.last_online, msgp::read_go_time_bytes), &["LastOnline"])
    }

    fn decode_field_online<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.online, msgp::read_bool_bytes), &["Online"])
    }

    fn decode_field_latency<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.latency.unmarshal_msg(bytes), &["Latency"])
    }

    fn decode_field_replicated_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_size, msgp::read_int64_bytes), &["ReplicatedSize"])
    }

    fn decode_field_replicated_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_count, msgp::read_int64_bytes), &["ReplicatedCount"])
    }

    fn decode_field_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.failed.unmarshal_msg(bytes), &["Failed"])
    }
}

const SR_METRIC_FIELDS: &[msgp::FieldDecoder<SRMetric>] = &[
    msgp::FieldDecoder { name: "DeploymentID", bit: 0, decode: SRMetric::decode_field_deployment_id },
    msgp::FieldDecoder { name: "Endpoint", bit: 0, decode: SRMetric::decode_field_endpoint },
    msgp::FieldDecoder { name: "TotalDowntime", bit: 0, decode: SRMetric::decode_field_total_downtime },
    msgp::FieldDecoder { name: "LastOnline", bit: 0, decode: SRMetric::decode_field_last_online },
    msgp::FieldDecoder { name: "Online", bit: 0, decode: SRMetric::decode_field_online },
    msgp::FieldDecoder { name: "Latency", bit: 0, decode: SRMetric::decode_field_latency },
    msgp::FieldDecoder { name: "ReplicatedSize", bit: 0, decode: SRMetric::decode_field_replicated_size },
    msgp::FieldDecoder { name: "ReplicatedCount", bit: 0, decode: SRMetric::decode_field_replicated_count },
    msgp::FieldDecoder { name: "Failed", bit: 0, decode: SRMetric::decode_field_failed },
];

impl SRMetricsSummary {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 7);
        output = msgp::append_string(output, "ActiveWorkers");
        output = self.active_workers.marshal_msg(output)?;
        output = msgp::append_string(output, "ReplicaSize");
        output = msgp::append_int64(output, self.replica_size as i64);
        output = msgp::append_string(output, "ReplicaCount");
        output = msgp::append_int64(output, self.replica_count as i64);
        output = msgp::append_string(output, "Queued");
        output = self.queued.marshal_msg(output)?;
        output = msgp::append_string(output, "Proxied");
        output = self.proxied.marshal_msg(output)?;
        output = msgp::append_string(output, "Metrics");
        output = msgp::append_map_of(output, self.metrics.iter(), |output, key| Ok(msgp::append_string(output, key)), |output, value| value.marshal_msg(output))?;
        output = msgp::append_string(output, "Uptime");
        output = msgp::append_int64(output, self.uptime as i64);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, SR_METRICS_SUMMARY_FIELDS)
    }

    fn decode_field_active_workers<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.active_workers.unmarshal_msg(bytes), &["ActiveWorkers"])
    }

    fn decode_field_replica_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replica_size, msgp::read_int64_bytes), &["ReplicaSize"])
    }

    fn decode_field_replica_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replica_count, msgp::read_int64_bytes), &["ReplicaCount"])
    }

    fn decode_field_queued<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.queued.unmarshal_msg(bytes), &["Queued"])
    }

    fn decode_field_proxied<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.proxied.unmarshal_msg(bytes), &["Proxied"])
    }

    fn decode_field_metrics<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.metrics, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| slot.unmarshal_msg(bytes)), &["Metrics"])
    }

    fn decode_field_uptime<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.uptime, msgp::read_int64_bytes), &["Uptime"])
    }
}

const SR_METRICS_SUMMARY_FIELDS: &[msgp::FieldDecoder<SRMetricsSummary>] = &[
    msgp::FieldDecoder { name: "ActiveWorkers", bit: 0, decode: SRMetricsSummary::decode_field_active_workers },
    msgp::FieldDecoder { name: "ReplicaSize", bit: 0, decode: SRMetricsSummary::decode_field_replica_size },
    msgp::FieldDecoder { name: "ReplicaCount", bit: 0, decode: SRMetricsSummary::decode_field_replica_count },
    msgp::FieldDecoder { name: "Queued", bit: 0, decode: SRMetricsSummary::decode_field_queued },
    msgp::FieldDecoder { name: "Proxied", bit: 0, decode: SRMetricsSummary::decode_field_proxied },
    msgp::FieldDecoder { name: "Metrics", bit: 0, decode: SRMetricsSummary::decode_field_metrics },
    msgp::FieldDecoder { name: "Uptime", bit: 0, decode: SRMetricsSummary::decode_field_uptime },
];

impl SRStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 8);
        output = msgp::append_string(output, "ReplicatedSize");
        output = msgp::append_int64(output, self.replicated_size as i64);
        output = msgp::append_string(output, "Failed");
        output = self.failed.marshal_msg(output)?;
        output = msgp::append_string(output, "ReplicatedCount");
        output = msgp::append_int64(output, self.replicated_count as i64);
        output = msgp::append_string(output, "Latency");
        output = self.latency.marshal_msg(output)?;
        output = msgp::append_string(output, "lt");
        output = msgp::append_option_of(output, self.xfer_rate_lrg.as_ref(), |output, value| value.marshal_msg(output))?;
        output = msgp::append_string(output, "st");
        output = msgp::append_option_of(output, self.xfer_rate_sml.as_ref(), |output, value| value.marshal_msg(output))?;
        output = msgp::append_string(output, "Endpoint");
        output = msgp::append_string(output, &self.endpoint);
        output = msgp::append_string(output, "Secure");
        output = msgp::append_bool(output, self.secure);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, SR_STATUS_FIELDS)
    }

    fn decode_field_replicated_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_size, msgp::read_int64_bytes), &["ReplicatedSize"])
    }

    fn decode_field_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.failed.unmarshal_msg(bytes), &["Failed"])
    }

    fn decode_field_replicated_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_count, msgp::read_int64_bytes), &["ReplicatedCount"])
    }

    fn decode_field_latency<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.latency.unmarshal_msg(bytes), &["Latency"])
    }

    fn decode_field_xfer_rate_lrg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.xfer_rate_lrg, |bytes, slot| slot.unmarshal_msg(bytes)), &["XferRateLrg"])
    }

    fn decode_field_xfer_rate_sml<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.xfer_rate_sml, |bytes, slot| slot.unmarshal_msg(bytes)), &["XferRateSml"])
    }

    fn decode_field_endpoint<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.endpoint, msgp::read_string_bytes), &["Endpoint"])
    }

    fn decode_field_secure<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.secure, msgp::read_bool_bytes), &["Secure"])
    }
}

const SR_STATUS_FIELDS: &[msgp::FieldDecoder<SRStatus>] = &[
    msgp::FieldDecoder { name: "ReplicatedSize", bit: 0, decode: SRStatus::decode_field_replicated_size },
    msgp::FieldDecoder { name: "Failed", bit: 0, decode: SRStatus::decode_field_failed },
    msgp::FieldDecoder { name: "ReplicatedCount", bit: 0, decode: SRStatus::decode_field_replicated_count },
    msgp::FieldDecoder { name: "Latency", bit: 0, decode: SRStatus::decode_field_latency },
    msgp::FieldDecoder { name: "lt", bit: 0, decode: SRStatus::decode_field_xfer_rate_lrg },
    msgp::FieldDecoder { name: "st", bit: 0, decode: SRStatus::decode_field_xfer_rate_sml },
    msgp::FieldDecoder { name: "Endpoint", bit: 0, decode: SRStatus::decode_field_endpoint },
    msgp::FieldDecoder { name: "Secure", bit: 0, decode: SRStatus::decode_field_secure },
];

// MANUAL(msgp_gen): SRStats: integer int64 with Rust type Arc<AtomicI64>

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file) =====

// PORTED(msgp): SRStats (Go: map of 3; M is map[string]*SRStatus: a nil entry is dropped on decode). The Rust
// struct keeps the shared fields behind Arc handles, so both directions go through them; the unexported
// ticker and lock are not part of the wire form.
impl SRStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "ReplicaSize");
        output = msgp::append_int64(output, self.replica_size.load(std::sync::atomic::Ordering::SeqCst));
        output = msgp::append_string(output, "ReplicaCount");
        output = msgp::append_int64(output, self.replica_count.load(std::sync::atomic::Ordering::SeqCst));
        output = msgp::append_string(output, "M");
        let statuses = self.status_by_deployment.read();
        msgp::append_map_of(output, statuses.iter(), |output, deployment| Ok(msgp::append_string(output, deployment)), |output, status| status.marshal_msg(output))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler: a field the message does not carry keeps its value.
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut wire = SrStatsOnWire::default();
        let rest = msgp::read_map_fields(&mut wire, bytes, SR_STATS_FIELDS)?;
        if let Some(size) = wire.replica_size {
            self.replica_size.store(size, std::sync::atomic::Ordering::SeqCst);
        }
        if let Some(count) = wire.replica_count {
            self.replica_count.store(count, std::sync::atomic::Ordering::SeqCst);
        }
        if let Some(statuses) = wire.statuses {
            *self.status_by_deployment.write() = statuses;
        }
        Ok(rest)
    }
}

/// The message of the statistics: every field is present only when the message carries it.
#[derive(Default)]
struct SrStatsOnWire {
    replica_size: Option<i64>,
    replica_count: Option<i64>,
    statuses: Option<HashMap<String, SRStatus>>,
}

impl SrStatsOnWire {
    fn decode_replica_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_some_into(bytes, &mut self.replica_size, |bytes, size| msgp::read_value_into(bytes, size, msgp::read_int64_bytes)), &["ReplicaSize"])
    }

    fn decode_replica_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_some_into(bytes, &mut self.replica_count, |bytes, count| msgp::read_value_into(bytes, count, msgp::read_int64_bytes)), &["ReplicaCount"])
    }

    fn decode_statuses<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let read_statuses = msgp::read_some_into(bytes, &mut self.statuses, |bytes, statuses| {
            msgp::read_present_map_into(
                bytes,
                statuses,
                |bytes, deployment| msgp::read_value_into(bytes, deployment, msgp::read_string_bytes),
                |bytes, status| status.unmarshal_msg(bytes),
            )
        });
        msgp::wrap(read_statuses, &["M"])
    }
}

const SR_STATS_FIELDS: &[msgp::FieldDecoder<SrStatsOnWire>] = &[
    msgp::FieldDecoder { name: "ReplicaSize", bit: 0, decode: SrStatsOnWire::decode_replica_size },
    msgp::FieldDecoder { name: "ReplicaCount", bit: 0, decode: SrStatsOnWire::decode_replica_count },
    msgp::FieldDecoder { name: "M", bit: 0, decode: SrStatsOnWire::decode_statuses },
];

#[cfg(test)]
mod tests;
