//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/bucket-replication-metrics_gen.go, go-src/cmd/bucket-replication-utils_gen.go, go-src/cmd/bucket-stats_gen.go, go-src/cmd/site-replication-metrics_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::prelude::Result;
use crate::reloc::replication::{ReplicationState, ResyncDecision, ResyncTargetDecision};
use crate::reloc::replication::timed::{RStat, ReplicationLastHour, ReplicationLastMinute};
use s3lite_msgp as msgp;

impl ReplicationState {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 10);
        output = msgp::append_string(output, "ReplicaTimeStamp");
        output = msgp::append_wire_time(output, self.replica_time_stamp.clone());
        output = msgp::append_string(output, "ReplicaStatus");
        output = msgp::append_string(output, &self.replica_status.0);
        output = msgp::append_string(output, "DeleteMarker");
        output = msgp::append_bool(output, self.delete_marker);
        output = msgp::append_string(output, "ReplicationTimeStamp");
        output = msgp::append_wire_time(output, self.replication_time_stamp.clone());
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
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replica_time_stamp, msgp::read_wire_time_bytes), &["ReplicaTimeStamp"])
    }

    fn decode_field_replica_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replica_status.0, msgp::read_string_bytes), &["ReplicaStatus"])
    }

    fn decode_field_delete_marker<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.delete_marker, msgp::read_bool_bytes), &["DeleteMarker"])
    }

    fn decode_field_replication_time_stamp<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replication_time_stamp, msgp::read_wire_time_bytes), &["ReplicationTimeStamp"])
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
        output = msgp::append_wire_time(output, self.reset_before_date.clone());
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
        msgp::wrap(msgp::read_value_into(bytes, &mut self.reset_before_date, msgp::read_wire_time_bytes), &["ResetBeforeDate"])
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
