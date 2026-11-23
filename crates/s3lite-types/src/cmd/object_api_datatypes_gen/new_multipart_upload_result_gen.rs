//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/object-api-datatypes_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::object_api_datatypes::NewMultipartUploadResult;
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

impl NewMultipartUploadResult {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "UploadID");
        output = msgp::append_string(output, &self.upload_id);
        output = msgp::append_string(output, "ChecksumAlgo");
        output = msgp::append_string(output, &self.checksum_algo);
        output = msgp::append_string(output, "ChecksumType");
        output = msgp::append_string(output, &self.checksum_type);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, NEW_MULTIPART_UPLOAD_RESULT_FIELDS)
    }

    fn decode_field_upload_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.upload_id, msgp::read_string_bytes), &["UploadID"])
    }

    fn decode_field_checksum_algo<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.checksum_algo, msgp::read_string_bytes), &["ChecksumAlgo"])
    }

    fn decode_field_checksum_type<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.checksum_type, msgp::read_string_bytes), &["ChecksumType"])
    }
}

const NEW_MULTIPART_UPLOAD_RESULT_FIELDS: &[msgp::FieldDecoder<NewMultipartUploadResult>] = &[
    msgp::FieldDecoder { name: "UploadID", bit: 0, decode: NewMultipartUploadResult::decode_field_upload_id },
    msgp::FieldDecoder { name: "ChecksumAlgo", bit: 0, decode: NewMultipartUploadResult::decode_field_checksum_algo },
    msgp::FieldDecoder { name: "ChecksumType", bit: 0, decode: NewMultipartUploadResult::decode_field_checksum_type },
];
