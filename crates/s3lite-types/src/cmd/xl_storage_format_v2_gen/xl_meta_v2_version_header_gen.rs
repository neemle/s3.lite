//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/xl-storage-format-v2_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::xl_storage_format_v2::XlMetaV2VersionHeader;
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

impl XlMetaV2VersionHeader {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_array_header(bytes, 7);
        output = msgp::append_bytes(output, &self.version_id[..]);
        output = msgp::append_int64(output, self.mod_time as i64);
        output = msgp::append_bytes(output, &self.signature[..]);
        output = self.type_.encode_msg(output);
        output = self.flags.encode_msg(output);
        output = msgp::append_uint8(output, self.ec_n as u8);
        output = msgp::append_uint8(output, self.ec_m as u8);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut bytes = msgp::read_tuple_header(bytes, 7)?;
        bytes = self.decode_field_version_id(bytes)?;
        bytes = self.decode_field_mod_time(bytes)?;
        bytes = self.decode_field_signature(bytes)?;
        bytes = self.decode_field_type_(bytes)?;
        bytes = self.decode_field_flags(bytes)?;
        bytes = self.decode_field_ec_n(bytes)?;
        bytes = self.decode_field_ec_m(bytes)?;
        Ok(bytes)
    }

    fn decode_field_version_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_exact_bytes(bytes, &mut self.version_id[..]), &["VersionID"])
    }

    fn decode_field_mod_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.mod_time, msgp::read_int64_bytes), &["ModTime"])
    }

    fn decode_field_signature<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_exact_bytes(bytes, &mut self.signature[..]), &["Signature"])
    }

    fn decode_field_type_<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.type_.unmarshal_msg(bytes), &["Type"])
    }

    fn decode_field_flags<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.flags.unmarshal_msg(bytes), &["Flags"])
    }

    fn decode_field_ec_n<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.ec_n, msgp::read_uint8_bytes), &["EcN"])
    }

    fn decode_field_ec_m<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.ec_m, msgp::read_uint8_bytes), &["EcM"])
    }
}


// MANUAL(msgp_gen): xlMetaDataDirDecoder: decode-only helper that reads just the data dir of a version (hand written reader)
