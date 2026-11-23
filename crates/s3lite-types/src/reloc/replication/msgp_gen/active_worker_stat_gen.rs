//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/bucket-replication-metrics_gen.go, go-src/cmd/bucket-replication-utils_gen.go, go-src/cmd/bucket-stats_gen.go, go-src/cmd/site-replication-metrics_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::prelude::Result;
use crate::reloc::replication::{
    ActiveWorkerStat, InQueueMetric, QStat, ReplicateDecision, ReplicationMRFStats, SMA,
    XferStats,
};
use s3lite_msgp as msgp;

impl ActiveWorkerStat {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "Curr");
        output = msgp::append_int(output, self.curr as i64);
        output = msgp::append_string(output, "Avg");
        output = msgp::append_float32(output, self.avg as f32);
        output = msgp::append_string(output, "Max");
        output = msgp::append_int(output, self.max as i64);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, ACTIVE_WORKER_STAT_FIELDS)
    }

    fn decode_field_curr<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.curr, msgp::read_int_bytes), &["Curr"])
    }

    fn decode_field_avg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.avg, msgp::read_float32_bytes), &["Avg"])
    }

    fn decode_field_max<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.max, msgp::read_int_bytes), &["Max"])
    }
}

const ACTIVE_WORKER_STAT_FIELDS: &[msgp::FieldDecoder<ActiveWorkerStat>] = &[
    msgp::FieldDecoder { name: "Curr", bit: 0, decode: ActiveWorkerStat::decode_field_curr },
    msgp::FieldDecoder { name: "Avg", bit: 0, decode: ActiveWorkerStat::decode_field_avg },
    msgp::FieldDecoder { name: "Max", bit: 0, decode: ActiveWorkerStat::decode_field_max },
];

impl InQueueMetric {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "cq");
        output = self.curr.encode_msg(output);
        output = msgp::append_string(output, "aq");
        output = self.avg.encode_msg(output);
        output = msgp::append_string(output, "pq");
        output = self.max.encode_msg(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, IN_QUEUE_METRIC_FIELDS)
    }

    fn decode_field_curr<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.curr.unmarshal_msg(bytes), &["Curr"])
    }

    fn decode_field_avg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.avg.unmarshal_msg(bytes), &["Avg"])
    }

    fn decode_field_max<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.max.unmarshal_msg(bytes), &["Max"])
    }
}

const IN_QUEUE_METRIC_FIELDS: &[msgp::FieldDecoder<InQueueMetric>] = &[
    msgp::FieldDecoder { name: "cq", bit: 0, decode: InQueueMetric::decode_field_curr },
    msgp::FieldDecoder { name: "aq", bit: 0, decode: InQueueMetric::decode_field_avg },
    msgp::FieldDecoder { name: "pq", bit: 0, decode: InQueueMetric::decode_field_max },
];

impl QStat {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 2);
        output = msgp::append_string(output, "Count");
        output = msgp::append_float64(output, self.count as f64);
        output = msgp::append_string(output, "Bytes");
        output = msgp::append_float64(output, self.bytes as f64);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, Q_STAT_FIELDS)
    }

    fn decode_field_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.count, msgp::read_float64_bytes), &["Count"])
    }

    fn decode_field_bytes<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bytes, msgp::read_float64_bytes), &["Bytes"])
    }
}

const Q_STAT_FIELDS: &[msgp::FieldDecoder<QStat>] = &[
    msgp::FieldDecoder { name: "Count", bit: 0, decode: QStat::decode_field_count },
    msgp::FieldDecoder { name: "Bytes", bit: 0, decode: QStat::decode_field_bytes },
];

impl ReplicationMRFStats {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "LastFailedCount");
        output = msgp::append_uint64(output, self.last_failed_count as u64);
        output = msgp::append_string(output, "TotalDroppedCount");
        output = msgp::append_uint64(output, self.total_dropped_count as u64);
        output = msgp::append_string(output, "TotalDroppedBytes");
        output = msgp::append_uint64(output, self.total_dropped_bytes as u64);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, REPLICATION_MRF_STATS_FIELDS)
    }

    fn decode_field_last_failed_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.last_failed_count, msgp::read_uint64_bytes), &["LastFailedCount"])
    }

    fn decode_field_total_dropped_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total_dropped_count, msgp::read_uint64_bytes), &["TotalDroppedCount"])
    }

    fn decode_field_total_dropped_bytes<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total_dropped_bytes, msgp::read_uint64_bytes), &["TotalDroppedBytes"])
    }
}

const REPLICATION_MRF_STATS_FIELDS: &[msgp::FieldDecoder<ReplicationMRFStats>] = &[
    msgp::FieldDecoder { name: "LastFailedCount", bit: 0, decode: ReplicationMRFStats::decode_field_last_failed_count },
    msgp::FieldDecoder { name: "TotalDroppedCount", bit: 0, decode: ReplicationMRFStats::decode_field_total_dropped_count },
    msgp::FieldDecoder { name: "TotalDroppedBytes", bit: 0, decode: ReplicationMRFStats::decode_field_total_dropped_bytes },
];

impl SMA {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 1);
        output = msgp::append_string(output, "CAvg");
        output = msgp::append_float64(output, self.c_avg as f64);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, SMA_FIELDS)
    }

    fn decode_field_c_avg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.c_avg, msgp::read_float64_bytes), &["CAvg"])
    }
}

const SMA_FIELDS: &[msgp::FieldDecoder<SMA>] = &[
    msgp::FieldDecoder { name: "CAvg", bit: 0, decode: SMA::decode_field_c_avg },
];

impl XferStats {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 4);
        output = msgp::append_string(output, "cr");
        output = msgp::append_float64(output, self.curr as f64);
        output = msgp::append_string(output, "av");
        output = msgp::append_float64(output, self.avg as f64);
        output = msgp::append_string(output, "p");
        output = msgp::append_float64(output, self.peak as f64);
        output = msgp::append_string(output, "n");
        output = msgp::append_int64(output, self.n as i64);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, XFER_STATS_FIELDS)
    }

    fn decode_field_curr<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.curr, msgp::read_float64_bytes), &["Curr"])
    }

    fn decode_field_avg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.avg, msgp::read_float64_bytes), &["Avg"])
    }

    fn decode_field_peak<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.peak, msgp::read_float64_bytes), &["Peak"])
    }

    fn decode_field_n<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.n, msgp::read_int64_bytes), &["N"])
    }
}

const XFER_STATS_FIELDS: &[msgp::FieldDecoder<XferStats>] = &[
    msgp::FieldDecoder { name: "cr", bit: 0, decode: XferStats::decode_field_curr },
    msgp::FieldDecoder { name: "av", bit: 0, decode: XferStats::decode_field_avg },
    msgp::FieldDecoder { name: "p", bit: 0, decode: XferStats::decode_field_peak },
    msgp::FieldDecoder { name: "n", bit: 0, decode: XferStats::decode_field_n },
];

impl ReplicateDecision {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        msgp::append_map_header(bytes, 0)
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, REPLICATE_DECISION_FIELDS)
    }
}

const REPLICATE_DECISION_FIELDS: &[msgp::FieldDecoder<ReplicateDecision>] = &[];
