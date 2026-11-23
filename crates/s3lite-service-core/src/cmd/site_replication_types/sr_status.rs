use crate::cmd::*;
use crate::prelude::*;
use crate::admin_types;
use crate::cmd::site_replication_types::constants::SR_STATUS_FIELDS;
use crate::cmd::site_replication_types::sr_metric::SRMetric;

// SRStatus has replication stats at deployment level
#[derive(Default, Serialize, Deserialize)]
pub struct SRStatus {
    #[serde(rename = "completedReplicationSize")]
    pub replicated_size: i64,
    // Total number of failed operations including metadata updates in the last minute
    #[serde(rename = "failedReplication")]
    pub failed: RTimedMetrics,
    // Total number of completed operations
    #[serde(rename = "replicationCount")]
    pub replicated_count: i64,
    // Replication latency information
    #[serde(rename = "replicationLatency")]
    pub latency: ReplicationLatency,
    // transfer rate for large uploads
    #[serde(rename = "largeTransferRate", alias = "lt")]
    pub xfer_rate_lrg: Option<XferStats>,
    // transfer rate for small uploads
    #[serde(rename = "smallTransferRate", alias = "st")]
    pub xfer_rate_sml: Option<XferStats>,
    // Endpoint is the replication target endpoint
    #[serde(skip)]
    pub endpoint: String,
    // Secure is true if the replication target endpoint is secure
    #[serde(skip)]
    pub secure: bool,
}

impl SRStatus {
    pub fn update_xfer_rate(&mut self, size: i64, duration: Duration) {
        let rate = if size > MIN_LARGE_OBJ_SIZE { &mut self.xfer_rate_lrg } else { &mut self.xfer_rate_sml };
        rate.as_mut().unwrap().add_size(size, duration);
    }

    /// The transfer rates of the large and small uploads and their total, by metric name.
    pub fn transfer_summary(&self) -> HashMap<RMetricName, XferStats> {
        let mut total = new_xfer_stats();
        let mut summary: HashMap<RMetricName, XferStats> = HashMap::new();
        for (name, rate) in [(LARGE, &self.xfer_rate_lrg), (SMALL, &self.xfer_rate_sml)] {
            if let Some(rate) = rate {
                summary.insert(name.to_string(), rate.duplicate());
                total = total.merge(rate);
            }
        }
        summary.insert(TOTAL.to_string(), total);
        summary
    }

    /// The metric of the replication target of `deployment_id`, with what is known about the health of its endpoint.
    pub fn to_metric(&self, deployment_id: &str, endpoint_health: &HashMap<String, EpHealth>) -> SRMetric {
        let mut metric = SRMetric {
            replicated_size: self.replicated_size,
            replicated_count: self.replicated_count,
            deployment_id: deployment_id.to_string(),
            failed: self.failed.to_metric(),
            xfer_stats: self.transfer_summary(),
            ..Default::default()
        };
        if let Some(health) = endpoint_health.get(&self.endpoint) {
            metric.endpoint = health.endpoint.clone();
            metric.total_downtime = health.offline_duration;
            metric.last_online = health.last_online;
            metric.online = health.online;
            metric.latency = admin_types::LatencyStat { curr: health.latency.curr, avg: health.latency.avg, max: health.latency.peak };
        }
        metric
    }
}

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

    pub(super) fn decode_field_replicated_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_size, msgp::read_int64_bytes), &["ReplicatedSize"])
    }

    pub(super) fn decode_field_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.failed.unmarshal_msg(bytes), &["Failed"])
    }

    pub(super) fn decode_field_replicated_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_count, msgp::read_int64_bytes), &["ReplicatedCount"])
    }

    pub(super) fn decode_field_latency<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.latency.unmarshal_msg(bytes), &["Latency"])
    }

    pub(super) fn decode_field_xfer_rate_lrg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.xfer_rate_lrg, |bytes, slot| slot.unmarshal_msg(bytes)), &["XferRateLrg"])
    }

    pub(super) fn decode_field_xfer_rate_sml<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.xfer_rate_sml, |bytes, slot| slot.unmarshal_msg(bytes)), &["XferRateSml"])
    }

    pub(super) fn decode_field_endpoint<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.endpoint, msgp::read_string_bytes), &["Endpoint"])
    }

    pub(super) fn decode_field_secure<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.secure, msgp::read_bool_bytes), &["Secure"])
    }
}
