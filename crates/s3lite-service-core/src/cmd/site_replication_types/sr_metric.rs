use crate::cmd::*;
use crate::prelude::*;
use crate::admin_types;
use s3lite_time::Timestamp;
use crate::cmd::site_replication_types::constants::SR_METRIC_FIELDS;

// SRMetric captures replication metrics for a deployment
#[derive(Default, Serialize, Deserialize)]
pub struct SRMetric {
    #[serde(rename = "deploymentID")]
    pub deployment_id: String,
    #[serde(rename = "endpoint")]
    pub endpoint: String,
    #[serde(rename = "totalDowntime")]
    pub total_downtime: Duration,
    #[serde(rename = "lastOnline")]
    pub last_online: Timestamp,
    #[serde(rename = "isOnline")]
    pub online: bool,
    #[serde(rename = "latency")]
    pub latency: admin_types::LatencyStat,

    // replication metrics across buckets roll up
    #[serde(rename = "replicatedSize")]
    pub replicated_size: i64,
    // Total number of completed operations
    #[serde(rename = "replicatedCount")]
    pub replicated_count: i64,
    // Failed captures replication errors in various time windows

    #[serde(rename = "failed")]
    pub failed: admin_types::TimedErrStats,

    #[serde(rename = "transferSummary")]
    pub xfer_stats: HashMap<RMetricName, XferStats>,
}

impl SRMetric {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// The bytes of the metric (nothing of it can fail to be written).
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

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, SR_METRIC_FIELDS)
    }

    pub(super) fn decode_field_deployment_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.deployment_id, msgp::read_string_bytes), &["DeploymentID"])
    }

    pub(super) fn decode_field_endpoint<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.endpoint, msgp::read_string_bytes), &["Endpoint"])
    }

    pub(super) fn decode_field_total_downtime<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total_downtime, msgp::read_duration_bytes), &["TotalDowntime"])
    }

    pub(super) fn decode_field_last_online<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.last_online, msgp::read_wire_time_bytes), &["LastOnline"])
    }

    pub(super) fn decode_field_online<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.online, msgp::read_bool_bytes), &["Online"])
    }

    pub(super) fn decode_field_latency<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.latency.unmarshal_msg(bytes), &["Latency"])
    }

    pub(super) fn decode_field_replicated_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_size, msgp::read_int64_bytes), &["ReplicatedSize"])
    }

    pub(super) fn decode_field_replicated_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_count, msgp::read_int64_bytes), &["ReplicatedCount"])
    }

    pub(super) fn decode_field_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.failed.unmarshal_msg(bytes), &["Failed"])
    }
}
