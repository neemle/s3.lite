//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/bucket-stats_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::bucket_stats::{
    BucketReplicationStat, BucketReplicationStats, BucketStats, BucketStatsMap, RMetricName,
    ReplQNodeStats, ReplicationLatency, ReplicationQueueStats,
};
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

impl BucketReplicationStat {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 14);
        output = self.encode_fields_1(output);
        output = self.encode_fields_2(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    fn encode_fields_1(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "ReplicatedSize");
        output = msgp::append_int64(output, self.replicated_size as i64);
        output = msgp::append_string(output, "ReplicaSize");
        output = msgp::append_int64(output, self.replica_size as i64);
        output = msgp::append_string(output, "FailStats");
        output = self.fail_stats.encode_msg(output);
        output = msgp::append_string(output, "Failed");
        output = self.failed.encode_msg(output);
        output = msgp::append_string(output, "ReplicatedCount");
        output = msgp::append_int64(output, self.replicated_count as i64);
        output = msgp::append_string(output, "Latency");
        output = self.latency.encode_msg(output);
        output = msgp::append_string(output, "BandWidthLimitInBytesPerSecond");
        output = msgp::append_int64(output, self.band_width_limit_in_bytes_per_second as i64);
        output = msgp::append_string(output, "CurrentBandwidthInBytesPerSecond");
        output = msgp::append_float64(output, self.current_bandwidth_in_bytes_per_second as f64);
        output = msgp::append_string(output, "lt");
        output = self.xfer_rate_lrg.encode_msg(output);
        output = msgp::append_string(output, "st");
        output = self.xfer_rate_sml.encode_msg(output);
        output = msgp::append_string(output, "PendingSize");
        output = msgp::append_int64(output, self.pending_size as i64);
        output
    }

    fn encode_fields_2(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "FailedSize");
        output = msgp::append_int64(output, self.failed_size as i64);
        output = msgp::append_string(output, "PendingCount");
        output = msgp::append_int64(output, self.pending_count as i64);
        output = msgp::append_string(output, "FailedCount");
        output = msgp::append_int64(output, self.failed_count as i64);
        output
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BUCKET_REPLICATION_STAT_FIELDS)
    }

    fn decode_field_replicated_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_size, msgp::read_int64_bytes), &["ReplicatedSize"])
    }

    fn decode_field_replica_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replica_size, msgp::read_int64_bytes), &["ReplicaSize"])
    }

    fn decode_field_fail_stats<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.fail_stats.unmarshal_msg(bytes), &["FailStats"])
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

    fn decode_field_band_width_limit_in_bytes_per_second<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.band_width_limit_in_bytes_per_second, msgp::read_int64_bytes), &["BandWidthLimitInBytesPerSecond"])
    }

    fn decode_field_current_bandwidth_in_bytes_per_second<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.current_bandwidth_in_bytes_per_second, msgp::read_float64_bytes), &["CurrentBandwidthInBytesPerSecond"])
    }

    fn decode_field_xfer_rate_lrg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_box_into(bytes, &mut self.xfer_rate_lrg, |bytes, slot| slot.unmarshal_msg(bytes)), &["XferRateLrg"])
    }

    fn decode_field_xfer_rate_sml<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_box_into(bytes, &mut self.xfer_rate_sml, |bytes, slot| slot.unmarshal_msg(bytes)), &["XferRateSml"])
    }

    fn decode_field_pending_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.pending_size, msgp::read_int64_bytes), &["PendingSize"])
    }

    fn decode_field_failed_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.failed_size, msgp::read_int64_bytes), &["FailedSize"])
    }

    fn decode_field_pending_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.pending_count, msgp::read_int64_bytes), &["PendingCount"])
    }

    fn decode_field_failed_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.failed_count, msgp::read_int64_bytes), &["FailedCount"])
    }
}

const BUCKET_REPLICATION_STAT_FIELDS: &[msgp::FieldDecoder<BucketReplicationStat>] = &[
    msgp::FieldDecoder { name: "ReplicatedSize", bit: 0, decode: BucketReplicationStat::decode_field_replicated_size },
    msgp::FieldDecoder { name: "ReplicaSize", bit: 0, decode: BucketReplicationStat::decode_field_replica_size },
    msgp::FieldDecoder { name: "FailStats", bit: 0, decode: BucketReplicationStat::decode_field_fail_stats },
    msgp::FieldDecoder { name: "Failed", bit: 0, decode: BucketReplicationStat::decode_field_failed },
    msgp::FieldDecoder { name: "ReplicatedCount", bit: 0, decode: BucketReplicationStat::decode_field_replicated_count },
    msgp::FieldDecoder { name: "Latency", bit: 0, decode: BucketReplicationStat::decode_field_latency },
    msgp::FieldDecoder { name: "BandWidthLimitInBytesPerSecond", bit: 0, decode: BucketReplicationStat::decode_field_band_width_limit_in_bytes_per_second },
    msgp::FieldDecoder { name: "CurrentBandwidthInBytesPerSecond", bit: 0, decode: BucketReplicationStat::decode_field_current_bandwidth_in_bytes_per_second },
    msgp::FieldDecoder { name: "lt", bit: 0, decode: BucketReplicationStat::decode_field_xfer_rate_lrg },
    msgp::FieldDecoder { name: "st", bit: 0, decode: BucketReplicationStat::decode_field_xfer_rate_sml },
    msgp::FieldDecoder { name: "PendingSize", bit: 0, decode: BucketReplicationStat::decode_field_pending_size },
    msgp::FieldDecoder { name: "FailedSize", bit: 0, decode: BucketReplicationStat::decode_field_failed_size },
    msgp::FieldDecoder { name: "PendingCount", bit: 0, decode: BucketReplicationStat::decode_field_pending_count },
    msgp::FieldDecoder { name: "FailedCount", bit: 0, decode: BucketReplicationStat::decode_field_failed_count },
];

impl BucketReplicationStats {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 11);
        output = msgp::append_string(output, "Stats");
        output = msgp::append_map_with(output, self.stats.iter(), |output, key| msgp::append_string(output, key), |output, value| value.encode_msg(output));
        output = msgp::append_string(output, "ReplicatedSize");
        output = msgp::append_int64(output, self.replicated_size as i64);
        output = msgp::append_string(output, "ReplicaSize");
        output = msgp::append_int64(output, self.replica_size as i64);
        output = msgp::append_string(output, "Failed");
        output = self.failed.encode_msg(output);
        output = msgp::append_string(output, "ReplicatedCount");
        output = msgp::append_int64(output, self.replicated_count as i64);
        output = msgp::append_string(output, "ReplicaCount");
        output = msgp::append_int64(output, self.replica_count as i64);
        output = msgp::append_string(output, "QStat");
        output = self.q_stat.encode_msg(output);
        output = msgp::append_string(output, "PendingSize");
        output = msgp::append_int64(output, self.pending_size as i64);
        output = msgp::append_string(output, "FailedSize");
        output = msgp::append_int64(output, self.failed_size as i64);
        output = msgp::append_string(output, "PendingCount");
        output = msgp::append_int64(output, self.pending_count as i64);
        output = msgp::append_string(output, "FailedCount");
        output = msgp::append_int64(output, self.failed_count as i64);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BUCKET_REPLICATION_STATS_FIELDS)
    }

    fn decode_field_stats<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_present_map_into(bytes, &mut self.stats, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| slot.unmarshal_msg(bytes)), &["Stats"])
    }

    fn decode_field_replicated_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_size, msgp::read_int64_bytes), &["ReplicatedSize"])
    }

    fn decode_field_replica_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replica_size, msgp::read_int64_bytes), &["ReplicaSize"])
    }

    fn decode_field_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.failed.unmarshal_msg(bytes), &["Failed"])
    }

    fn decode_field_replicated_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_count, msgp::read_int64_bytes), &["ReplicatedCount"])
    }

    fn decode_field_replica_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replica_count, msgp::read_int64_bytes), &["ReplicaCount"])
    }

    fn decode_field_q_stat<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.q_stat.unmarshal_msg(bytes), &["QStat"])
    }

    fn decode_field_pending_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.pending_size, msgp::read_int64_bytes), &["PendingSize"])
    }

    fn decode_field_failed_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.failed_size, msgp::read_int64_bytes), &["FailedSize"])
    }

    fn decode_field_pending_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.pending_count, msgp::read_int64_bytes), &["PendingCount"])
    }

    fn decode_field_failed_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.failed_count, msgp::read_int64_bytes), &["FailedCount"])
    }
}

const BUCKET_REPLICATION_STATS_FIELDS: &[msgp::FieldDecoder<BucketReplicationStats>] = &[
    msgp::FieldDecoder { name: "Stats", bit: 0, decode: BucketReplicationStats::decode_field_stats },
    msgp::FieldDecoder { name: "ReplicatedSize", bit: 0, decode: BucketReplicationStats::decode_field_replicated_size },
    msgp::FieldDecoder { name: "ReplicaSize", bit: 0, decode: BucketReplicationStats::decode_field_replica_size },
    msgp::FieldDecoder { name: "Failed", bit: 0, decode: BucketReplicationStats::decode_field_failed },
    msgp::FieldDecoder { name: "ReplicatedCount", bit: 0, decode: BucketReplicationStats::decode_field_replicated_count },
    msgp::FieldDecoder { name: "ReplicaCount", bit: 0, decode: BucketReplicationStats::decode_field_replica_count },
    msgp::FieldDecoder { name: "QStat", bit: 0, decode: BucketReplicationStats::decode_field_q_stat },
    msgp::FieldDecoder { name: "PendingSize", bit: 0, decode: BucketReplicationStats::decode_field_pending_size },
    msgp::FieldDecoder { name: "FailedSize", bit: 0, decode: BucketReplicationStats::decode_field_failed_size },
    msgp::FieldDecoder { name: "PendingCount", bit: 0, decode: BucketReplicationStats::decode_field_pending_count },
    msgp::FieldDecoder { name: "FailedCount", bit: 0, decode: BucketReplicationStats::decode_field_failed_count },
];

impl BucketStats {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 4);
        output = msgp::append_string(output, "Uptime");
        output = msgp::append_int64(output, self.uptime as i64);
        output = msgp::append_string(output, "ReplicationStats");
        output = self.replication_stats.encode_msg(output);
        output = msgp::append_string(output, "QueueStats");
        output = self.queue_stats.encode_msg(output);
        output = msgp::append_string(output, "ProxyStats");
        output = self.proxy_stats.encode_msg(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BUCKET_STATS_FIELDS)
    }

    fn decode_field_uptime<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.uptime, msgp::read_int64_bytes), &["Uptime"])
    }

    fn decode_field_replication_stats<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.replication_stats.unmarshal_msg(bytes), &["ReplicationStats"])
    }

    fn decode_field_queue_stats<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.queue_stats.unmarshal_msg(bytes), &["QueueStats"])
    }

    fn decode_field_proxy_stats<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.proxy_stats.unmarshal_msg(bytes), &["ProxyStats"])
    }
}

const BUCKET_STATS_FIELDS: &[msgp::FieldDecoder<BucketStats>] = &[
    msgp::FieldDecoder { name: "Uptime", bit: 0, decode: BucketStats::decode_field_uptime },
    msgp::FieldDecoder { name: "ReplicationStats", bit: 0, decode: BucketStats::decode_field_replication_stats },
    msgp::FieldDecoder { name: "QueueStats", bit: 0, decode: BucketStats::decode_field_queue_stats },
    msgp::FieldDecoder { name: "ProxyStats", bit: 0, decode: BucketStats::decode_field_proxy_stats },
];

impl BucketStatsMap {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 2);
        output = msgp::append_string(output, "Stats");
        output = msgp::append_map_with(output, self.stats.iter(), |output, key| msgp::append_string(output, key), |output, value| value.encode_msg(output));
        output = msgp::append_string(output, "Timestamp");
        output = msgp::append_go_time(output, self.timestamp.clone());
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BUCKET_STATS_MAP_FIELDS)
    }

    fn decode_field_stats<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.stats, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| slot.unmarshal_msg(bytes)), &["Stats"])
    }

    fn decode_field_timestamp<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.timestamp, msgp::read_go_time_bytes), &["Timestamp"])
    }
}

const BUCKET_STATS_MAP_FIELDS: &[msgp::FieldDecoder<BucketStatsMap>] = &[
    msgp::FieldDecoder { name: "Stats", bit: 0, decode: BucketStatsMap::decode_field_stats },
    msgp::FieldDecoder { name: "Timestamp", bit: 0, decode: BucketStatsMap::decode_field_timestamp },
];

pub fn r_metric_name_marshal_msg(value: &RMetricName, bytes: Vec<u8>) -> Result<Vec<u8>> {
    let output = bytes;
    Ok(msgp::append_string(output, value))
}

#[cfg(test)]
pub(crate) fn r_metric_name_unmarshal_msg<'a>(value: &mut RMetricName, bytes: &'a [u8]) -> Result<&'a [u8]> {
    msgp::wrap(msgp::read_value_into(bytes, value, msgp::read_string_bytes), &["RMetricName"])
}

impl ReplQNodeStats {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 5);
        output = msgp::append_string(output, "NodeName");
        output = msgp::append_string(output, &self.node_name);
        output = msgp::append_string(output, "Uptime");
        output = msgp::append_int64(output, self.uptime as i64);
        output = msgp::append_string(output, "ActiveWorkers");
        output = self.active_workers.encode_msg(output);
        output = msgp::append_string(output, "QStats");
        output = self.q_stats.encode_msg(output);
        output = msgp::append_string(output, "MRFStats");
        output = self.mrf_stats.encode_msg(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, REPL_Q_NODE_STATS_FIELDS)
    }

    fn decode_field_node_name<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.node_name, msgp::read_string_bytes), &["NodeName"])
    }

    fn decode_field_uptime<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.uptime, msgp::read_int64_bytes), &["Uptime"])
    }

    fn decode_field_active_workers<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.active_workers.unmarshal_msg(bytes), &["ActiveWorkers"])
    }

    fn decode_field_q_stats<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.q_stats.unmarshal_msg(bytes), &["QStats"])
    }

    fn decode_field_mrf_stats<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.mrf_stats.unmarshal_msg(bytes), &["MRFStats"])
    }
}

const REPL_Q_NODE_STATS_FIELDS: &[msgp::FieldDecoder<ReplQNodeStats>] = &[
    msgp::FieldDecoder { name: "NodeName", bit: 0, decode: ReplQNodeStats::decode_field_node_name },
    msgp::FieldDecoder { name: "Uptime", bit: 0, decode: ReplQNodeStats::decode_field_uptime },
    msgp::FieldDecoder { name: "ActiveWorkers", bit: 0, decode: ReplQNodeStats::decode_field_active_workers },
    msgp::FieldDecoder { name: "QStats", bit: 0, decode: ReplQNodeStats::decode_field_q_stats },
    msgp::FieldDecoder { name: "MRFStats", bit: 0, decode: ReplQNodeStats::decode_field_mrf_stats },
];

impl ReplicationLatency {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 1);
        output = msgp::append_string(output, "UploadHistogram");
        output = self.upload_histogram.encode_msg(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, REPLICATION_LATENCY_FIELDS)
    }

    fn decode_field_upload_histogram<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.upload_histogram.unmarshal_msg(bytes), &["UploadHistogram"])
    }
}

const REPLICATION_LATENCY_FIELDS: &[msgp::FieldDecoder<ReplicationLatency>] = &[
    msgp::FieldDecoder { name: "UploadHistogram", bit: 0, decode: ReplicationLatency::decode_field_upload_histogram },
];

impl ReplicationQueueStats {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 2);
        output = msgp::append_string(output, "Nodes");
        output = msgp::append_array_with(output, self.nodes.iter(), |output, item| item.encode_msg(output));
        output = msgp::append_string(output, "Uptime");
        output = msgp::append_int64(output, self.uptime as i64);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, REPLICATION_QUEUE_STATS_FIELDS)
    }

    fn decode_field_nodes<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.nodes, |bytes, slot| slot.unmarshal_msg(bytes)), &["Nodes"])
    }

    fn decode_field_uptime<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.uptime, msgp::read_int64_bytes), &["Uptime"])
    }
}

const REPLICATION_QUEUE_STATS_FIELDS: &[msgp::FieldDecoder<ReplicationQueueStats>] = &[
    msgp::FieldDecoder { name: "Nodes", bit: 0, decode: ReplicationQueueStats::decode_field_nodes },
    msgp::FieldDecoder { name: "Uptime", bit: 0, decode: ReplicationQueueStats::decode_field_uptime },
];
