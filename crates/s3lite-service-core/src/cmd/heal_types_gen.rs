//! msgp codecs (MarshalMsg / UnmarshalMsg), emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::heal_types::PartialOperation;
use s3lite_msgp as msgp;
use anyhow::Result;

impl PartialOperation {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 8);
        output = msgp::append_string(output, "Bucket");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "Object");
        output = msgp::append_string(output, &self.object);
        output = msgp::append_string(output, "VersionID");
        output = msgp::append_string(output, &self.version_id);
        output = msgp::append_string(output, "Versions");
        output = msgp::append_bytes(output, &self.versions[..]);
        output = msgp::append_string(output, "SetIndex");
        output = msgp::append_int(output, self.set_index as i64);
        output = msgp::append_string(output, "PoolIndex");
        output = msgp::append_int(output, self.pool_index as i64);
        output = msgp::append_string(output, "Queued");
        output = msgp::append_wire_time(output, self.queued.clone());
        output = msgp::append_string(output, "BitrotScan");
        output = msgp::append_bool(output, self.bitrot_scan);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, PARTIAL_OPERATION_FIELDS)
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    fn decode_field_object<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.object, msgp::read_string_bytes), &["Object"])
    }

    fn decode_field_version_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version_id, msgp::read_string_bytes), &["VersionID"])
    }

    fn decode_field_versions<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.versions, msgp::read_bytes_bytes), &["Versions"])
    }

    fn decode_field_set_index<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.set_index, msgp::read_int_bytes), &["SetIndex"])
    }

    fn decode_field_pool_index<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.pool_index, msgp::read_int_bytes), &["PoolIndex"])
    }

    fn decode_field_queued<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.queued, msgp::read_wire_time_bytes), &["Queued"])
    }

    fn decode_field_bitrot_scan<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bitrot_scan, msgp::read_bool_bytes), &["BitrotScan"])
    }
}

const PARTIAL_OPERATION_FIELDS: &[msgp::FieldDecoder<PartialOperation>] = &[
    msgp::FieldDecoder { name: "Bucket", bit: 0, decode: PartialOperation::decode_field_bucket },
    msgp::FieldDecoder { name: "Object", bit: 0, decode: PartialOperation::decode_field_object },
    msgp::FieldDecoder { name: "VersionID", bit: 0, decode: PartialOperation::decode_field_version_id },
    msgp::FieldDecoder { name: "Versions", bit: 0, decode: PartialOperation::decode_field_versions },
    msgp::FieldDecoder { name: "SetIndex", bit: 0, decode: PartialOperation::decode_field_set_index },
    msgp::FieldDecoder { name: "PoolIndex", bit: 0, decode: PartialOperation::decode_field_pool_index },
    msgp::FieldDecoder { name: "Queued", bit: 0, decode: PartialOperation::decode_field_queued },
    msgp::FieldDecoder { name: "BitrotScan", bit: 0, decode: PartialOperation::decode_field_bitrot_scan },
];
