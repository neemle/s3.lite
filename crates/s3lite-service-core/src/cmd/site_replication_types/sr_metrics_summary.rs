use crate::cmd::*;
use crate::prelude::*;
use crate::cmd::site_replication_types::constants::SR_METRICS_SUMMARY_FIELDS;
use crate::cmd::site_replication_types::sr_metric::SRMetric;

// SRMetricsSummary captures summary of replication counts across buckets on site
// along with op metrics rollup.
#[derive(Default, Serialize, Deserialize)]
pub struct SRMetricsSummary {
    // op metrics roll up
    #[serde(rename = "activeWorkers")]
    pub active_workers: ActiveWorkerStat,

    // Total Replica size in bytes
    #[serde(rename = "replicaSize")]
    pub replica_size: i64,

    // Total number of replica received
    #[serde(rename = "replicaCount")]
    pub replica_count: i64,
    // Queued operations
    #[serde(rename = "queued")]
    pub queued: InQueueMetric,
    // Proxy stats
    #[serde(rename = "proxied")]
    pub proxied: ProxyMetric,
    // replication metrics summary for each site replication peer
    #[serde(rename = "replMetrics")]
    pub metrics: HashMap<String, SRMetric>,
    // uptime of node being queried for site replication metrics
    #[serde(rename = "uptime")]
    pub uptime: i64,
}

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
        output = msgp::append_map_header(output, self.metrics.len() as u32);
        for (key, metric) in &self.metrics {
            output = msgp::append_string(output, key);
            output = metric.encode_msg(output);
        }
        output = msgp::append_string(output, "Uptime");
        output = msgp::append_int64(output, self.uptime as i64);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, SR_METRICS_SUMMARY_FIELDS)
    }

    pub(super) fn decode_field_active_workers<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.active_workers.unmarshal_msg(bytes), &["ActiveWorkers"])
    }

    pub(super) fn decode_field_replica_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replica_size, msgp::read_int64_bytes), &["ReplicaSize"])
    }

    pub(super) fn decode_field_replica_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replica_count, msgp::read_int64_bytes), &["ReplicaCount"])
    }

    pub(super) fn decode_field_queued<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.queued.unmarshal_msg(bytes), &["Queued"])
    }

    pub(super) fn decode_field_proxied<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.proxied.unmarshal_msg(bytes), &["Proxied"])
    }

    pub(super) fn decode_field_metrics<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.metrics, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| slot.unmarshal_msg(bytes)), &["Metrics"])
    }

    pub(super) fn decode_field_uptime<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.uptime, msgp::read_int64_bytes), &["Uptime"])
    }
}
