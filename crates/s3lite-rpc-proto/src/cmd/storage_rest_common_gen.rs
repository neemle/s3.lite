//! msgp codecs (MarshalMsg / UnmarshalMsg), emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::storage_rest_common::{NsScannerOptions, NsScannerResp};
use s3lite_msgp as msgp;
use crate::prelude::Result;

impl NsScannerOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "id");
        output = msgp::append_string(output, &self.disk_id);
        output = msgp::append_string(output, "m");
        output = msgp::append_int(output, self.scan_mode as i64);
        output = msgp::append_string(output, "c");
        output = msgp::append_option_with(output, self.cache.as_deref(), |output, value| value.marshal_msg(output));
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, NS_SCANNER_OPTIONS_FIELDS)
    }

    fn decode_field_disk_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.disk_id, msgp::read_string_bytes), &["DiskID"])
    }

    fn decode_field_scan_mode<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.scan_mode, msgp::read_int_bytes), &["ScanMode"])
    }

    fn decode_field_cache<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_boxed_option_into(bytes, &mut self.cache, |bytes, slot| slot.unmarshal_msg(bytes)), &["Cache"])
    }
}

const NS_SCANNER_OPTIONS_FIELDS: &[msgp::FieldDecoder<NsScannerOptions>] = &[
    msgp::FieldDecoder { name: "id", bit: 0, decode: NsScannerOptions::decode_field_disk_id },
    msgp::FieldDecoder { name: "m", bit: 0, decode: NsScannerOptions::decode_field_scan_mode },
    msgp::FieldDecoder { name: "c", bit: 0, decode: NsScannerOptions::decode_field_cache },
];

impl NsScannerResp {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 2);
        output = msgp::append_string(output, "u");
        output = msgp::append_option_with(output, self.update.as_deref(), |output, value| value.marshal_msg(output));
        output = msgp::append_string(output, "f");
        output = msgp::append_option_with(output, self.final_.as_deref(), |output, value| value.marshal_msg(output));
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, NS_SCANNER_RESP_FIELDS)
    }

    fn decode_field_update<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_boxed_option_into(bytes, &mut self.update, |bytes, slot| slot.unmarshal_msg(bytes)), &["Update"])
    }

    fn decode_field_final_<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_boxed_option_into(bytes, &mut self.final_, |bytes, slot| slot.unmarshal_msg(bytes)), &["Final"])
    }
}

const NS_SCANNER_RESP_FIELDS: &[msgp::FieldDecoder<NsScannerResp>] = &[
    msgp::FieldDecoder { name: "u", bit: 0, decode: NsScannerResp::decode_field_update },
    msgp::FieldDecoder { name: "f", bit: 0, decode: NsScannerResp::decode_field_final_ },
];

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file) =====
#[cfg(test)]
#[path = "storage_rest_common_gen_tests.rs"]
mod storage_rest_common_gen_tests;
