//! msgp codecs (MarshalMsg / UnmarshalMsg), emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::replication_types::{ResyncStatusType, TargetReplicationResyncStatus};
use s3lite_msgp as msgp;
use anyhow::Result;

impl ResyncStatusType {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let output = bytes;
        msgp::append_int(output, self.0 as i64)
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.0, msgp::read_int_bytes), &["ResyncStatusType"])
    }
}

impl TargetReplicationResyncStatus {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 11);
        output = msgp::append_string(output, "st");
        output = msgp::append_wire_time(output, self.start_time.clone());
        output = msgp::append_string(output, "lst");
        output = msgp::append_wire_time(output, self.last_update.clone());
        output = msgp::append_string(output, "id");
        output = msgp::append_string(output, &self.resync_id);
        output = msgp::append_string(output, "rdt");
        output = msgp::append_wire_time(output, self.resync_before_date.clone());
        output = msgp::append_string(output, "rst");
        output = self.resync_status.encode_msg(output);
        output = msgp::append_string(output, "fs");
        output = msgp::append_int64(output, self.failed_size as i64);
        output = msgp::append_string(output, "frc");
        output = msgp::append_int64(output, self.failed_count as i64);
        output = msgp::append_string(output, "rs");
        output = msgp::append_int64(output, self.replicated_size as i64);
        output = msgp::append_string(output, "rrc");
        output = msgp::append_int64(output, self.replicated_count as i64);
        output = msgp::append_string(output, "bkt");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "obj");
        output = msgp::append_string(output, &self.object);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, TARGET_REPLICATION_RESYNC_STATUS_FIELDS)
    }

    fn decode_field_start_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.start_time, msgp::read_wire_time_bytes), &["StartTime"])
    }

    fn decode_field_last_update<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.last_update, msgp::read_wire_time_bytes), &["LastUpdate"])
    }

    fn decode_field_resync_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.resync_id, msgp::read_string_bytes), &["ResyncID"])
    }

    fn decode_field_resync_before_date<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.resync_before_date, msgp::read_wire_time_bytes), &["ResyncBeforeDate"])
    }

    fn decode_field_resync_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.resync_status.unmarshal_msg(bytes), &["ResyncStatus"])
    }

    fn decode_field_failed_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.failed_size, msgp::read_int64_bytes), &["FailedSize"])
    }

    fn decode_field_failed_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.failed_count, msgp::read_int64_bytes), &["FailedCount"])
    }

    fn decode_field_replicated_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_size, msgp::read_int64_bytes), &["ReplicatedSize"])
    }

    fn decode_field_replicated_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_count, msgp::read_int64_bytes), &["ReplicatedCount"])
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    fn decode_field_object<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.object, msgp::read_string_bytes), &["Object"])
    }
}

const TARGET_REPLICATION_RESYNC_STATUS_FIELDS: &[msgp::FieldDecoder<TargetReplicationResyncStatus>] = &[
    msgp::FieldDecoder { name: "st", bit: 0, decode: TargetReplicationResyncStatus::decode_field_start_time },
    msgp::FieldDecoder { name: "lst", bit: 0, decode: TargetReplicationResyncStatus::decode_field_last_update },
    msgp::FieldDecoder { name: "id", bit: 0, decode: TargetReplicationResyncStatus::decode_field_resync_id },
    msgp::FieldDecoder { name: "rdt", bit: 0, decode: TargetReplicationResyncStatus::decode_field_resync_before_date },
    msgp::FieldDecoder { name: "rst", bit: 0, decode: TargetReplicationResyncStatus::decode_field_resync_status },
    msgp::FieldDecoder { name: "fs", bit: 0, decode: TargetReplicationResyncStatus::decode_field_failed_size },
    msgp::FieldDecoder { name: "frc", bit: 0, decode: TargetReplicationResyncStatus::decode_field_failed_count },
    msgp::FieldDecoder { name: "rs", bit: 0, decode: TargetReplicationResyncStatus::decode_field_replicated_size },
    msgp::FieldDecoder { name: "rrc", bit: 0, decode: TargetReplicationResyncStatus::decode_field_replicated_count },
    msgp::FieldDecoder { name: "bkt", bit: 0, decode: TargetReplicationResyncStatus::decode_field_bucket },
    msgp::FieldDecoder { name: "obj", bit: 0, decode: TargetReplicationResyncStatus::decode_field_object },
];
