//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/batch-authz_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use anyhow::Result;
use crate::batch_authz::BatchJobSubmitter;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_msgp as msgp;

impl BatchJobSubmitter {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 7);
        output = msgp::append_string(output, "v");
        output = msgp::append_int(output, self.version as i64);
        output = msgp::append_string(output, "t");
        output = msgp::append_string(output, &self.type_);
        output = msgp::append_string(output, "ak");
        output = msgp::append_string(output, &self.access_key);
        output = msgp::append_string(output, "pu");
        output = msgp::append_string(output, &self.parent_user);
        output = msgp::append_string(output, "ua");
        output = msgp::append_go_time(output, self.updated_at.clone());
        output = msgp::append_string(output, "rb");
        output = msgp::append_go_time(output, self.revoked_before.clone());
        output = msgp::append_string(output, "bd");
        output = msgp::append_bytes(output, &self.binding[..]);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_JOB_SUBMITTER_FIELDS)
    }

    fn decode_field_version<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version, msgp::read_int_bytes), &["Version"])
    }

    fn decode_field_type_<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.type_, msgp::read_string_bytes), &["Type"])
    }

    fn decode_field_access_key<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.access_key, msgp::read_string_bytes), &["AccessKey"])
    }

    fn decode_field_parent_user<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.parent_user, msgp::read_string_bytes), &["ParentUser"])
    }

    fn decode_field_updated_at<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.updated_at, msgp::read_go_time_bytes), &["UpdatedAt"])
    }

    fn decode_field_revoked_before<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.revoked_before, msgp::read_go_time_bytes), &["RevokedBefore"])
    }

    fn decode_field_binding<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.binding, msgp::read_bytes_bytes), &["Binding"])
    }
}

const BATCH_JOB_SUBMITTER_FIELDS: &[msgp::FieldDecoder<BatchJobSubmitter>] = &[
    msgp::FieldDecoder { name: "v", bit: 0, decode: BatchJobSubmitter::decode_field_version },
    msgp::FieldDecoder { name: "t", bit: 0, decode: BatchJobSubmitter::decode_field_type_ },
    msgp::FieldDecoder { name: "ak", bit: 0, decode: BatchJobSubmitter::decode_field_access_key },
    msgp::FieldDecoder { name: "pu", bit: 0, decode: BatchJobSubmitter::decode_field_parent_user },
    msgp::FieldDecoder { name: "ua", bit: 0, decode: BatchJobSubmitter::decode_field_updated_at },
    msgp::FieldDecoder { name: "rb", bit: 0, decode: BatchJobSubmitter::decode_field_revoked_before },
    msgp::FieldDecoder { name: "bd", bit: 0, decode: BatchJobSubmitter::decode_field_binding },
];
