//! msgp codecs (MarshalMsg / UnmarshalMsg), emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::site_replication_types::{SRMetric, SRMetricsSummary, SRStatus};
use s3lite_msgp as msgp;
use anyhow::Result;

impl SRMetric {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 9);
        output = msgp::append_string(output, "DeploymentID");
        output = msgp::append_string(output, &self.deployment_id);
        output = msgp::append_string(output, "Endpoint");
        output = msgp::append_string(output, &self.endpoint);
        output = msgp::append_string(output, "TotalDowntime");
        output = msgp::append_duration(output, self.total_downtime.as_nanos() as i64);
        output = msgp::append_string(output, "LastOnline");
        output = msgp::append_wire_time(output, self.last_online.clone());
        output = msgp::append_string(output, "Online");
        output = msgp::append_bool(output, self.online);
        output = msgp::append_string(output, "Latency");
        output = self.latency.encode_msg(output);
        output = msgp::append_string(output, "ReplicatedSize");
        output = msgp::append_int64(output, self.replicated_size as i64);
        output = msgp::append_string(output, "ReplicatedCount");
        output = msgp::append_int64(output, self.replicated_count as i64);
        output = msgp::append_string(output, "Failed");
        output = self.failed.encode_msg(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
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
        msgp::wrap(msgp::read_value_into(bytes, &mut self.last_online, msgp::read_wire_time_bytes), &["LastOnline"])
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
        output = self.active_workers.encode_msg(output);
        output = msgp::append_string(output, "ReplicaSize");
        output = msgp::append_int64(output, self.replica_size as i64);
        output = msgp::append_string(output, "ReplicaCount");
        output = msgp::append_int64(output, self.replica_count as i64);
        output = msgp::append_string(output, "Queued");
        output = self.queued.encode_msg(output);
        output = msgp::append_string(output, "Proxied");
        output = self.proxied.encode_msg(output);
        output = msgp::append_string(output, "Metrics");
        output = msgp::append_map_with(output, self.metrics.iter(), |output, key| msgp::append_string(output, key), |output, value| value.encode_msg(output));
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
        output = self.failed.encode_msg(output);
        output = msgp::append_string(output, "ReplicatedCount");
        output = msgp::append_int64(output, self.replicated_count as i64);
        output = msgp::append_string(output, "Latency");
        output = self.latency.encode_msg(output);
        output = msgp::append_string(output, "lt");
        output = msgp::append_option_with(output, self.xfer_rate_lrg.as_ref(), |output, value| value.encode_msg(output));
        output = msgp::append_string(output, "st");
        output = msgp::append_option_with(output, self.xfer_rate_sml.as_ref(), |output, value| value.encode_msg(output));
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
