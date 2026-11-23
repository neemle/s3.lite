//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/xl-storage-format-v2_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::xl_storage_format_v2::{ChecksumAlgo, ErasureAlgo, VersionType, XlFlags, XlMetaV2DeleteMarker};
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

impl ChecksumAlgo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let output = bytes;
        msgp::append_uint8(output, self.0 as u8)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.0, msgp::read_uint8_bytes), &["ChecksumAlgo"])
    }
}

impl ErasureAlgo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let output = bytes;
        msgp::append_uint8(output, self.0 as u8)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.0, msgp::read_uint8_bytes), &["ErasureAlgo"])
    }
}

impl VersionType {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let output = bytes;
        msgp::append_uint8(output, self.0 as u8)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.0, msgp::read_uint8_bytes), &["VersionType"])
    }
}

impl XlFlags {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let output = bytes;
        msgp::append_uint8(output, self.0 as u8)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.0, msgp::read_uint8_bytes), &["xlFlags"])
    }
}

impl XlMetaV2DeleteMarker {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, self.wire_field_count());
        output = msgp::append_string(output, "ID");
        output = msgp::append_bytes(output, &self.version_id[..]);
        output = msgp::append_string(output, "MTime");
        output = msgp::append_int64(output, self.mod_time as i64);
        if !self.meta_sys.is_nil() {
            output = msgp::append_string(output, "MetaSys");
            output = msgp::append_map_with(output, self.meta_sys.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_bytes(output, &value[..]));
        }
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    fn wire_field_count(&self) -> u32 {
        let omitted = [self.meta_sys.is_nil()];
        3 - omitted.iter().filter(|flag| **flag).count() as u32
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (rest, seen) = msgp::read_map_fields_masked(self, bytes, XL_META_V2_DELETE_MARKER_FIELDS)?;
        self.clear_omitted_fields_1(seen);
        Ok(rest)
    }

    fn clear_omitted_fields_1(&mut self, seen: u32) {
        msgp::clear_unless_seen(seen, 0x1, &mut self.meta_sys);
    }

    fn decode_field_version_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_exact_bytes(bytes, &mut self.version_id[..]), &["VersionID"])
    }

    fn decode_field_mod_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.mod_time, msgp::read_int64_bytes), &["ModTime"])
    }

    fn decode_field_meta_sys<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut *self.meta_sys, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_bytes_bytes)), &["MetaSys"])
    }
}

const XL_META_V2_DELETE_MARKER_FIELDS: &[msgp::FieldDecoder<XlMetaV2DeleteMarker>] = &[
    msgp::FieldDecoder { name: "ID", bit: 0, decode: XlMetaV2DeleteMarker::decode_field_version_id },
    msgp::FieldDecoder { name: "MTime", bit: 0, decode: XlMetaV2DeleteMarker::decode_field_mod_time },
    msgp::FieldDecoder { name: "MetaSys", bit: 0x1, decode: XlMetaV2DeleteMarker::decode_field_meta_sys },
];

// MANUAL(msgp_gen): xlMetaDataDirDecoder: decode-only helper that reads just the data dir of a version (hand written reader)
