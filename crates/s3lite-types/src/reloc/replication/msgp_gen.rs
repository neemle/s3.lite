//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/bucket-replication-metrics_gen.go, go-src/cmd/bucket-replication-utils_gen.go, go-src/cmd/bucket-stats_gen.go, go-src/cmd/site-replication-metrics_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::prelude::Result;
use crate::reloc::replication::{
    ActiveWorkerStat, InQueueMetric, QStat, ReplicateDecision, ReplicationMRFStats,
    ReplicationState, ResyncDecision, ResyncTargetDecision, SMA, XferStats,
};
use crate::reloc::replication::timed::{RStat, RTimedMetrics, ReplicationLastHour, ReplicationLastMinute};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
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

impl ReplicationState {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 10);
        output = msgp::append_string(output, "ReplicaTimeStamp");
        output = msgp::append_go_time(output, self.replica_time_stamp.clone());
        output = msgp::append_string(output, "ReplicaStatus");
        output = msgp::append_string(output, &self.replica_status.0);
        output = msgp::append_string(output, "DeleteMarker");
        output = msgp::append_bool(output, self.delete_marker);
        output = msgp::append_string(output, "ReplicationTimeStamp");
        output = msgp::append_go_time(output, self.replication_time_stamp.clone());
        output = msgp::append_string(output, "ReplicationStatusInternal");
        output = msgp::append_string(output, &self.replication_status_internal);
        output = msgp::append_string(output, "VersionPurgeStatusInternal");
        output = msgp::append_string(output, &self.version_purge_status_internal);
        output = msgp::append_string(output, "ReplicateDecisionStr");
        output = msgp::append_string(output, &self.replicate_decision_str);
        output = msgp::append_string(output, "Targets");
        output = msgp::append_map_with(output, self.targets.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_string(output, &value.0));
        output = msgp::append_string(output, "PurgeTargets");
        output = msgp::append_map_with(output, self.purge_targets.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_string(output, &value.0));
        output = msgp::append_string(output, "ResetStatusesMap");
        output = msgp::append_map_with(output, self.reset_statuses_map.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_string(output, value));
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, REPLICATION_STATE_FIELDS)
    }

    fn decode_field_replica_time_stamp<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replica_time_stamp, msgp::read_go_time_bytes), &["ReplicaTimeStamp"])
    }

    fn decode_field_replica_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replica_status.0, msgp::read_string_bytes), &["ReplicaStatus"])
    }

    fn decode_field_delete_marker<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.delete_marker, msgp::read_bool_bytes), &["DeleteMarker"])
    }

    fn decode_field_replication_time_stamp<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replication_time_stamp, msgp::read_go_time_bytes), &["ReplicationTimeStamp"])
    }

    fn decode_field_replication_status_internal<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replication_status_internal, msgp::read_string_bytes), &["ReplicationStatusInternal"])
    }

    fn decode_field_version_purge_status_internal<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version_purge_status_internal, msgp::read_string_bytes), &["VersionPurgeStatusInternal"])
    }

    fn decode_field_replicate_decision_str<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicate_decision_str, msgp::read_string_bytes), &["ReplicateDecisionStr"])
    }

    fn decode_field_targets<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.targets, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, &mut slot.0, msgp::read_string_bytes)), &["Targets"])
    }

    fn decode_field_purge_targets<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.purge_targets, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, &mut slot.0, msgp::read_string_bytes)), &["PurgeTargets"])
    }

    fn decode_field_reset_statuses_map<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.reset_statuses_map, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["ResetStatusesMap"])
    }
}

const REPLICATION_STATE_FIELDS: &[msgp::FieldDecoder<ReplicationState>] = &[
    msgp::FieldDecoder { name: "ReplicaTimeStamp", bit: 0, decode: ReplicationState::decode_field_replica_time_stamp },
    msgp::FieldDecoder { name: "ReplicaStatus", bit: 0, decode: ReplicationState::decode_field_replica_status },
    msgp::FieldDecoder { name: "DeleteMarker", bit: 0, decode: ReplicationState::decode_field_delete_marker },
    msgp::FieldDecoder { name: "ReplicationTimeStamp", bit: 0, decode: ReplicationState::decode_field_replication_time_stamp },
    msgp::FieldDecoder { name: "ReplicationStatusInternal", bit: 0, decode: ReplicationState::decode_field_replication_status_internal },
    msgp::FieldDecoder { name: "VersionPurgeStatusInternal", bit: 0, decode: ReplicationState::decode_field_version_purge_status_internal },
    msgp::FieldDecoder { name: "ReplicateDecisionStr", bit: 0, decode: ReplicationState::decode_field_replicate_decision_str },
    msgp::FieldDecoder { name: "Targets", bit: 0, decode: ReplicationState::decode_field_targets },
    msgp::FieldDecoder { name: "PurgeTargets", bit: 0, decode: ReplicationState::decode_field_purge_targets },
    msgp::FieldDecoder { name: "ResetStatusesMap", bit: 0, decode: ReplicationState::decode_field_reset_statuses_map },
];

impl ResyncDecision {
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
        msgp::read_map_fields(self, bytes, RESYNC_DECISION_FIELDS)
    }
}

const RESYNC_DECISION_FIELDS: &[msgp::FieldDecoder<ResyncDecision>] = &[];

impl ResyncTargetDecision {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "Replicate");
        output = msgp::append_bool(output, self.replicate);
        output = msgp::append_string(output, "ResetID");
        output = msgp::append_string(output, &self.reset_id);
        output = msgp::append_string(output, "ResetBeforeDate");
        output = msgp::append_go_time(output, self.reset_before_date.clone());
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, RESYNC_TARGET_DECISION_FIELDS)
    }

    fn decode_field_replicate<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicate, msgp::read_bool_bytes), &["Replicate"])
    }

    fn decode_field_reset_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.reset_id, msgp::read_string_bytes), &["ResetID"])
    }

    fn decode_field_reset_before_date<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.reset_before_date, msgp::read_go_time_bytes), &["ResetBeforeDate"])
    }
}

const RESYNC_TARGET_DECISION_FIELDS: &[msgp::FieldDecoder<ResyncTargetDecision>] = &[
    msgp::FieldDecoder { name: "Replicate", bit: 0, decode: ResyncTargetDecision::decode_field_replicate },
    msgp::FieldDecoder { name: "ResetID", bit: 0, decode: ResyncTargetDecision::decode_field_reset_id },
    msgp::FieldDecoder { name: "ResetBeforeDate", bit: 0, decode: ResyncTargetDecision::decode_field_reset_before_date },
];

impl ReplicationLastHour {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 2);
        output = msgp::append_string(output, "Totals");
        output = msgp::append_array_with(output, self.totals.iter(), |output, item| item.encode_msg(output));
        output = msgp::append_string(output, "LastMin");
        output = msgp::append_int64(output, self.last_min as i64);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, REPLICATION_LAST_HOUR_FIELDS)
    }

    fn decode_field_totals<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_fixed_array_into(bytes, &mut self.totals[..], |bytes, slot| slot.unmarshal_msg(bytes)), &["Totals"])
    }

    fn decode_field_last_min<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.last_min, msgp::read_int64_bytes), &["LastMin"])
    }
}

const REPLICATION_LAST_HOUR_FIELDS: &[msgp::FieldDecoder<ReplicationLastHour>] = &[
    msgp::FieldDecoder { name: "Totals", bit: 0, decode: ReplicationLastHour::decode_field_totals },
    msgp::FieldDecoder { name: "LastMin", bit: 0, decode: ReplicationLastHour::decode_field_last_min },
];

impl ReplicationLastMinute {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 1);
        output = msgp::append_string(output, "LastMinute");
        output = self.last_minute.encode_msg(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, REPLICATION_LAST_MINUTE_FIELDS)
    }

    fn decode_field_last_minute<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.last_minute.unmarshal_msg(bytes), &["LastMinute"])
    }
}

const REPLICATION_LAST_MINUTE_FIELDS: &[msgp::FieldDecoder<ReplicationLastMinute>] = &[
    msgp::FieldDecoder { name: "LastMinute", bit: 0, decode: ReplicationLastMinute::decode_field_last_minute },
];

impl RStat {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 2);
        output = msgp::append_string(output, "Count");
        output = msgp::append_int64(output, self.count as i64);
        output = msgp::append_string(output, "Bytes");
        output = msgp::append_int64(output, self.bytes as i64);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, R_STAT_FIELDS)
    }

    fn decode_field_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.count, msgp::read_int64_bytes), &["Count"])
    }

    fn decode_field_bytes<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bytes, msgp::read_int64_bytes), &["Bytes"])
    }
}

const R_STAT_FIELDS: &[msgp::FieldDecoder<RStat>] = &[
    msgp::FieldDecoder { name: "Count", bit: 0, decode: RStat::decode_field_count },
    msgp::FieldDecoder { name: "Bytes", bit: 0, decode: RStat::decode_field_bytes },
];

impl RTimedMetrics {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 4);
        output = msgp::append_string(output, "LastHour");
        output = self.last_hour.encode_msg(output);
        output = msgp::append_string(output, "SinceUptime");
        output = self.since_uptime.encode_msg(output);
        output = msgp::append_string(output, "LastMinute");
        output = self.last_minute.encode_msg(output);
        output = msgp::append_string(output, "ErrCounts");
        output = msgp::append_map_with(output, self.err_counts.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_int(output, *value as i64));
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, R_TIMED_METRICS_FIELDS)
    }

    fn decode_field_last_hour<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.last_hour.unmarshal_msg(bytes), &["LastHour"])
    }

    fn decode_field_since_uptime<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.since_uptime.unmarshal_msg(bytes), &["SinceUptime"])
    }

    fn decode_field_last_minute<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.last_minute.unmarshal_msg(bytes), &["LastMinute"])
    }

    fn decode_field_err_counts<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.err_counts, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_int_bytes)), &["ErrCounts"])
    }
}

const R_TIMED_METRICS_FIELDS: &[msgp::FieldDecoder<RTimedMetrics>] = &[
    msgp::FieldDecoder { name: "LastHour", bit: 0, decode: RTimedMetrics::decode_field_last_hour },
    msgp::FieldDecoder { name: "SinceUptime", bit: 0, decode: RTimedMetrics::decode_field_since_uptime },
    msgp::FieldDecoder { name: "LastMinute", bit: 0, decode: RTimedMetrics::decode_field_last_minute },
    msgp::FieldDecoder { name: "ErrCounts", bit: 0, decode: RTimedMetrics::decode_field_err_counts },
];
