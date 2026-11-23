//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/metacache_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::metacache::ScanStatus;
use s3lite_types::prelude::Result;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_msgp as msgp;

impl crate::cmd::metacache::Metacache {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 13);
        output = self.encode_fields_1(output);
        output = self.encode_fields_2(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    fn encode_fields_1(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "end");
        output = msgp::append_go_time(output, self.ended.clone());
        output = msgp::append_string(output, "st");
        output = msgp::append_go_time(output, self.started.clone());
        output = msgp::append_string(output, "lh");
        output = msgp::append_go_time(output, self.last_handout.clone());
        output = msgp::append_string(output, "u");
        output = msgp::append_go_time(output, self.last_update.clone());
        output = msgp::append_string(output, "b");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "flt");
        output = msgp::append_string(output, &self.filter);
        output = msgp::append_string(output, "id");
        output = msgp::append_string(output, &self.id);
        output = msgp::append_string(output, "err");
        output = msgp::append_string(output, &self.error);
        output = msgp::append_string(output, "root");
        output = msgp::append_string(output, &self.root);
        output = msgp::append_string(output, "fnf");
        output = msgp::append_bool(output, self.file_not_found);
        output = msgp::append_string(output, "stat");
        output = msgp::append_uint8(output, self.status as u8);
        output
    }

    fn encode_fields_2(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "rec");
        output = msgp::append_bool(output, self.recursive);
        output = msgp::append_string(output, "v");
        output = msgp::append_uint8(output, self.data_version as u8);
        output
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, METACACHE_FIELDS)
    }

    fn decode_field_ended<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.ended, msgp::read_go_time_bytes), &["ended"])
    }

    fn decode_field_started<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.started, msgp::read_go_time_bytes), &["started"])
    }

    fn decode_field_last_handout<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.last_handout, msgp::read_go_time_bytes), &["lastHandout"])
    }

    fn decode_field_last_update<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.last_update, msgp::read_go_time_bytes), &["lastUpdate"])
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["bucket"])
    }

    fn decode_field_filter<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.filter, msgp::read_string_bytes), &["filter"])
    }

    fn decode_field_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.id, msgp::read_string_bytes), &["id"])
    }

    fn decode_field_error<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.error, msgp::read_string_bytes), &["error"])
    }

    fn decode_field_root<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.root, msgp::read_string_bytes), &["root"])
    }

    fn decode_field_file_not_found<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.file_not_found, msgp::read_bool_bytes), &["fileNotFound"])
    }

    fn decode_field_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.status, msgp::read_uint8_bytes), &["status"])
    }

    fn decode_field_recursive<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.recursive, msgp::read_bool_bytes), &["recursive"])
    }

    fn decode_field_data_version<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.data_version, msgp::read_uint8_bytes), &["dataVersion"])
    }
}

const METACACHE_FIELDS: &[msgp::FieldDecoder<crate::cmd::metacache::Metacache>] = &[
    msgp::FieldDecoder { name: "end", bit: 0, decode: crate::cmd::metacache::Metacache::decode_field_ended },
    msgp::FieldDecoder { name: "st", bit: 0, decode: crate::cmd::metacache::Metacache::decode_field_started },
    msgp::FieldDecoder { name: "lh", bit: 0, decode: crate::cmd::metacache::Metacache::decode_field_last_handout },
    msgp::FieldDecoder { name: "u", bit: 0, decode: crate::cmd::metacache::Metacache::decode_field_last_update },
    msgp::FieldDecoder { name: "b", bit: 0, decode: crate::cmd::metacache::Metacache::decode_field_bucket },
    msgp::FieldDecoder { name: "flt", bit: 0, decode: crate::cmd::metacache::Metacache::decode_field_filter },
    msgp::FieldDecoder { name: "id", bit: 0, decode: crate::cmd::metacache::Metacache::decode_field_id },
    msgp::FieldDecoder { name: "err", bit: 0, decode: crate::cmd::metacache::Metacache::decode_field_error },
    msgp::FieldDecoder { name: "root", bit: 0, decode: crate::cmd::metacache::Metacache::decode_field_root },
    msgp::FieldDecoder { name: "fnf", bit: 0, decode: crate::cmd::metacache::Metacache::decode_field_file_not_found },
    msgp::FieldDecoder { name: "stat", bit: 0, decode: crate::cmd::metacache::Metacache::decode_field_status },
    msgp::FieldDecoder { name: "rec", bit: 0, decode: crate::cmd::metacache::Metacache::decode_field_recursive },
    msgp::FieldDecoder { name: "v", bit: 0, decode: crate::cmd::metacache::Metacache::decode_field_data_version },
];

pub fn scan_status_marshal_msg(value: &ScanStatus, bytes: Vec<u8>) -> Result<Vec<u8>> {
    let output = bytes;
    Ok(msgp::append_uint8(output, *value as u8))
}

pub fn scan_status_unmarshal_msg<'a>(value: &mut ScanStatus, bytes: &'a [u8]) -> Result<&'a [u8]> {
    msgp::wrap(msgp::read_value_into(bytes, value, msgp::read_uint8_bytes), &["scanStatus"])
}
