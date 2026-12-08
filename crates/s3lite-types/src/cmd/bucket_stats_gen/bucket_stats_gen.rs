//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/bucket-stats_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::bucket_stats::{
    BucketStats, BucketStatsMap, RMetricName, ReplQNodeStats, ReplicationLatency,
    ReplicationQueueStats,
};
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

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
        output = msgp::append_wire_time(output, self.timestamp.clone());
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
        msgp::wrap(msgp::read_value_into(bytes, &mut self.timestamp, msgp::read_wire_time_bytes), &["Timestamp"])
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

pub fn r_metric_name_unmarshal_msg<'a>(value: &mut RMetricName, bytes: &'a [u8]) -> Result<&'a [u8]> {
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
