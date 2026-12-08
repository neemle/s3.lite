//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/object-api-datatypes_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::object_api_datatypes::ReplicateObjectInfo;
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

impl ReplicateObjectInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 26);
        output = self.encode_fields_1(output);
        output = self.encode_fields_2(output);
        output = self.encode_fields_3(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    fn encode_fields_1(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "Name");
        output = msgp::append_string(output, &self.name);
        output = msgp::append_string(output, "Bucket");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "VersionID");
        output = msgp::append_string(output, &self.version_id);
        output = msgp::append_string(output, "ETag");
        output = msgp::append_string(output, &self.e_tag);
        output = msgp::append_string(output, "Size");
        output = msgp::append_int64(output, self.size as i64);
        output = msgp::append_string(output, "ActualSize");
        output = msgp::append_int64(output, self.actual_size as i64);
        output = msgp::append_string(output, "ModTime");
        output = msgp::append_wire_time(output, self.mod_time.clone());
        output = msgp::append_string(output, "UserTags");
        output = msgp::append_string(output, &self.user_tags);
        output = msgp::append_string(output, "SSEC");
        output = msgp::append_bool(output, self.ssec);
        output = msgp::append_string(output, "ReplicationStatus");
        output = msgp::append_string(output, &self.replication_status.0);
        output = msgp::append_string(output, "ReplicationStatusInternal");
        output = msgp::append_string(output, &self.replication_status_internal);
        output
    }

    fn encode_fields_2(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "VersionPurgeStatusInternal");
        output = msgp::append_string(output, &self.version_purge_status_internal);
        output = msgp::append_string(output, "VersionPurgeStatus");
        output = msgp::append_string(output, &self.version_purge_status.0);
        output = msgp::append_string(output, "ReplicationState");
        output = self.replication_state.encode_msg(output);
        output = msgp::append_string(output, "DeleteMarker");
        output = msgp::append_bool(output, self.delete_marker);
        output = msgp::append_string(output, "OpType");
        output = msgp::append_int32(output, self.op_type.0 as i32);
        output = msgp::append_string(output, "EventType");
        output = msgp::append_string(output, &self.event_type);
        output = msgp::append_string(output, "RetryCount");
        output = msgp::append_uint32(output, self.retry_count as u32);
        output = msgp::append_string(output, "ResetID");
        output = msgp::append_string(output, &self.reset_id);
        output = msgp::append_string(output, "Dsc");
        output = self.dsc.encode_msg(output);
        output = msgp::append_string(output, "ExistingObjResync");
        output = self.existing_obj_resync.encode_msg(output);
        output = msgp::append_string(output, "TargetArn");
        output = msgp::append_string(output, &self.target_arn);
        output
    }

    fn encode_fields_3(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "TargetStatuses");
        output = msgp::append_map_with(output, self.target_statuses.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_string(output, &value.0));
        output = msgp::append_string(output, "TargetPurgeStatuses");
        output = msgp::append_map_with(output, self.target_purge_statuses.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_string(output, &value.0));
        output = msgp::append_string(output, "ReplicationTimestamp");
        output = msgp::append_wire_time(output, self.replication_timestamp.clone());
        output = msgp::append_string(output, "Checksum");
        output = msgp::append_bytes(output, &self.checksum[..]);
        output
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, REPLICATE_OBJECT_INFO_FIELDS)
    }

    fn decode_field_name<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.name, msgp::read_string_bytes), &["Name"])
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    fn decode_field_version_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version_id, msgp::read_string_bytes), &["VersionID"])
    }

    fn decode_field_e_tag<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.e_tag, msgp::read_string_bytes), &["ETag"])
    }

    fn decode_field_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.size, msgp::read_int64_bytes), &["Size"])
    }

    fn decode_field_actual_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.actual_size, msgp::read_int64_bytes), &["ActualSize"])
    }

    fn decode_field_mod_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.mod_time, msgp::read_wire_time_bytes), &["ModTime"])
    }

    fn decode_field_user_tags<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.user_tags, msgp::read_string_bytes), &["UserTags"])
    }

    fn decode_field_ssec<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.ssec, msgp::read_bool_bytes), &["SSEC"])
    }

    fn decode_field_replication_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replication_status.0, msgp::read_string_bytes), &["ReplicationStatus"])
    }

    fn decode_field_replication_status_internal<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replication_status_internal, msgp::read_string_bytes), &["ReplicationStatusInternal"])
    }

    fn decode_field_version_purge_status_internal<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version_purge_status_internal, msgp::read_string_bytes), &["VersionPurgeStatusInternal"])
    }

    fn decode_field_version_purge_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version_purge_status.0, msgp::read_string_bytes), &["VersionPurgeStatus"])
    }

    fn decode_field_replication_state<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.replication_state.unmarshal_msg(bytes), &["ReplicationState"])
    }

    fn decode_field_delete_marker<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.delete_marker, msgp::read_bool_bytes), &["DeleteMarker"])
    }

    fn decode_field_op_type<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.op_type.0, msgp::read_int32_bytes), &["OpType"])
    }

    fn decode_field_event_type<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.event_type, msgp::read_string_bytes), &["EventType"])
    }

    fn decode_field_retry_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.retry_count, msgp::read_uint32_bytes), &["RetryCount"])
    }

    fn decode_field_reset_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.reset_id, msgp::read_string_bytes), &["ResetID"])
    }

    fn decode_field_dsc<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.dsc.unmarshal_msg(bytes), &["Dsc"])
    }

    fn decode_field_existing_obj_resync<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.existing_obj_resync.unmarshal_msg(bytes), &["ExistingObjResync"])
    }

    fn decode_field_target_arn<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.target_arn, msgp::read_string_bytes), &["TargetArn"])
    }

    fn decode_field_target_statuses<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.target_statuses, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, &mut slot.0, msgp::read_string_bytes)), &["TargetStatuses"])
    }

    fn decode_field_target_purge_statuses<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.target_purge_statuses, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, &mut slot.0, msgp::read_string_bytes)), &["TargetPurgeStatuses"])
    }

    fn decode_field_replication_timestamp<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replication_timestamp, msgp::read_wire_time_bytes), &["ReplicationTimestamp"])
    }

    fn decode_field_checksum<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.checksum, msgp::read_bytes_bytes), &["Checksum"])
    }
}

const REPLICATE_OBJECT_INFO_FIELDS: &[msgp::FieldDecoder<ReplicateObjectInfo>] = &[
    msgp::FieldDecoder { name: "Name", bit: 0, decode: ReplicateObjectInfo::decode_field_name },
    msgp::FieldDecoder { name: "Bucket", bit: 0, decode: ReplicateObjectInfo::decode_field_bucket },
    msgp::FieldDecoder { name: "VersionID", bit: 0, decode: ReplicateObjectInfo::decode_field_version_id },
    msgp::FieldDecoder { name: "ETag", bit: 0, decode: ReplicateObjectInfo::decode_field_e_tag },
    msgp::FieldDecoder { name: "Size", bit: 0, decode: ReplicateObjectInfo::decode_field_size },
    msgp::FieldDecoder { name: "ActualSize", bit: 0, decode: ReplicateObjectInfo::decode_field_actual_size },
    msgp::FieldDecoder { name: "ModTime", bit: 0, decode: ReplicateObjectInfo::decode_field_mod_time },
    msgp::FieldDecoder { name: "UserTags", bit: 0, decode: ReplicateObjectInfo::decode_field_user_tags },
    msgp::FieldDecoder { name: "SSEC", bit: 0, decode: ReplicateObjectInfo::decode_field_ssec },
    msgp::FieldDecoder { name: "ReplicationStatus", bit: 0, decode: ReplicateObjectInfo::decode_field_replication_status },
    msgp::FieldDecoder { name: "ReplicationStatusInternal", bit: 0, decode: ReplicateObjectInfo::decode_field_replication_status_internal },
    msgp::FieldDecoder { name: "VersionPurgeStatusInternal", bit: 0, decode: ReplicateObjectInfo::decode_field_version_purge_status_internal },
    msgp::FieldDecoder { name: "VersionPurgeStatus", bit: 0, decode: ReplicateObjectInfo::decode_field_version_purge_status },
    msgp::FieldDecoder { name: "ReplicationState", bit: 0, decode: ReplicateObjectInfo::decode_field_replication_state },
    msgp::FieldDecoder { name: "DeleteMarker", bit: 0, decode: ReplicateObjectInfo::decode_field_delete_marker },
    msgp::FieldDecoder { name: "OpType", bit: 0, decode: ReplicateObjectInfo::decode_field_op_type },
    msgp::FieldDecoder { name: "EventType", bit: 0, decode: ReplicateObjectInfo::decode_field_event_type },
    msgp::FieldDecoder { name: "RetryCount", bit: 0, decode: ReplicateObjectInfo::decode_field_retry_count },
    msgp::FieldDecoder { name: "ResetID", bit: 0, decode: ReplicateObjectInfo::decode_field_reset_id },
    msgp::FieldDecoder { name: "Dsc", bit: 0, decode: ReplicateObjectInfo::decode_field_dsc },
    msgp::FieldDecoder { name: "ExistingObjResync", bit: 0, decode: ReplicateObjectInfo::decode_field_existing_obj_resync },
    msgp::FieldDecoder { name: "TargetArn", bit: 0, decode: ReplicateObjectInfo::decode_field_target_arn },
    msgp::FieldDecoder { name: "TargetStatuses", bit: 0, decode: ReplicateObjectInfo::decode_field_target_statuses },
    msgp::FieldDecoder { name: "TargetPurgeStatuses", bit: 0, decode: ReplicateObjectInfo::decode_field_target_purge_statuses },
    msgp::FieldDecoder { name: "ReplicationTimestamp", bit: 0, decode: ReplicateObjectInfo::decode_field_replication_timestamp },
    msgp::FieldDecoder { name: "Checksum", bit: 0, decode: ReplicateObjectInfo::decode_field_checksum },
];
