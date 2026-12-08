//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/xl-storage-format-v1_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::xl_storage_format_v1::{StatInfo, XlMetaV1Object, XlMetaV1ObjectSrv, XL_V1_SECTION_MSGP};
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

impl StatInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 5);
        output = msgp::append_string(output, "Size");
        output = msgp::append_int64(output, self.size as i64);
        output = msgp::append_string(output, "ModTime");
        output = msgp::append_wire_time(output, self.mod_time.clone());
        output = msgp::append_string(output, "Name");
        output = msgp::append_string(output, &self.name);
        output = msgp::append_string(output, "Dir");
        output = msgp::append_bool(output, self.dir);
        output = msgp::append_string(output, "Mode");
        output = msgp::append_uint32(output, self.mode as u32);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, STAT_INFO_FIELDS)
    }

    fn decode_field_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.size, msgp::read_int64_bytes), &["Size"])
    }

    fn decode_field_mod_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.mod_time, msgp::read_wire_time_bytes), &["ModTime"])
    }

    fn decode_field_name<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.name, msgp::read_string_bytes), &["Name"])
    }

    fn decode_field_dir<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.dir, msgp::read_bool_bytes), &["Dir"])
    }

    fn decode_field_mode<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.mode, msgp::read_uint32_bytes), &["Mode"])
    }
}

const STAT_INFO_FIELDS: &[msgp::FieldDecoder<StatInfo>] = &[
    msgp::FieldDecoder { name: "Size", bit: 0, decode: StatInfo::decode_field_size },
    msgp::FieldDecoder { name: "ModTime", bit: 0, decode: StatInfo::decode_field_mod_time },
    msgp::FieldDecoder { name: "Name", bit: 0, decode: StatInfo::decode_field_name },
    msgp::FieldDecoder { name: "Dir", bit: 0, decode: StatInfo::decode_field_dir },
    msgp::FieldDecoder { name: "Mode", bit: 0, decode: StatInfo::decode_field_mode },
];

impl XlMetaV1ObjectSrv {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 1);
        output = msgp::append_string(output, "Release");
        output = msgp::append_string(output, &self.release);
        output
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, XL_META_V1_OBJECT_SRV_FIELDS)
    }

    fn decode_field_release<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.release, msgp::read_string_bytes), &["Release"])
    }
}

const XL_META_V1_OBJECT_SRV_FIELDS: &[msgp::FieldDecoder<XlMetaV1ObjectSrv>] = &[
    msgp::FieldDecoder { name: "Release", bit: 0, decode: XlMetaV1ObjectSrv::decode_field_release },
];

impl XlMetaV1Object {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 9);
        output = msgp::append_string(output, "Version");
        output = msgp::append_string(output, &self.version);
        output = msgp::append_string(output, "Format");
        output = msgp::append_string(output, &self.format);
        output = msgp::append_string(output, "Stat");
        output = self.stat.encode_msg(output);
        output = msgp::append_string(output, "Erasure");
        output = self.erasure.encode_msg(output);
        output = msgp::append_string(output, XL_V1_SECTION_MSGP.get());
        output = self.srv.encode_msg(output);
        output = msgp::append_string(output, "Meta");
        output = msgp::append_option_or_with(output, self.meta.as_ref(), |output| msgp::append_map_header(output, 0), |output, value| msgp::append_map_with(output, value.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_string(output, value)));
        output = msgp::append_string(output, "Parts");
        output = msgp::append_array_with(output, self.parts.iter(), |output, item| item.encode_msg(output));
        output = msgp::append_string(output, "VersionID");
        output = msgp::append_string(output, &self.version_id);
        output = msgp::append_string(output, "DataDir");
        output = msgp::append_string(output, &self.data_dir);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, &XL_META_V1_OBJECT_FIELDS)
    }

    fn decode_field_version<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version, msgp::read_string_bytes), &["Version"])
    }

    fn decode_field_format<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.format, msgp::read_string_bytes), &["Format"])
    }

    fn decode_field_stat<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.stat.unmarshal_msg(bytes), &["Stat"])
    }

    fn decode_field_erasure<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.erasure.unmarshal_msg(bytes), &["Erasure"])
    }

    fn decode_field_srv<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.srv.unmarshal_msg(bytes), &[XL_V1_SECTION_MSGP.get()])
    }

    fn decode_field_meta<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_some_into(bytes, &mut self.meta, |bytes, slot| msgp::read_map_into(bytes, slot, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes))), &["Meta"])
    }

    fn decode_field_parts<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.parts, |bytes, slot| slot.unmarshal_msg(bytes)), &["Parts"])
    }

    fn decode_field_version_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version_id, msgp::read_string_bytes), &["VersionID"])
    }

    fn decode_field_data_dir<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.data_dir, msgp::read_string_bytes), &["DataDir"])
    }
}

static XL_META_V1_OBJECT_FIELDS: std::sync::LazyLock<Vec<msgp::FieldDecoder<XlMetaV1Object>>> = std::sync::LazyLock::new(|| vec![
    msgp::FieldDecoder { name: "Version", bit: 0, decode: XlMetaV1Object::decode_field_version },
    msgp::FieldDecoder { name: "Format", bit: 0, decode: XlMetaV1Object::decode_field_format },
    msgp::FieldDecoder { name: "Stat", bit: 0, decode: XlMetaV1Object::decode_field_stat },
    msgp::FieldDecoder { name: "Erasure", bit: 0, decode: XlMetaV1Object::decode_field_erasure },
    msgp::FieldDecoder { name: XL_V1_SECTION_MSGP.get(), bit: 0, decode: XlMetaV1Object::decode_field_srv },
    msgp::FieldDecoder { name: "Meta", bit: 0, decode: XlMetaV1Object::decode_field_meta },
    msgp::FieldDecoder { name: "Parts", bit: 0, decode: XlMetaV1Object::decode_field_parts },
    msgp::FieldDecoder { name: "VersionID", bit: 0, decode: XlMetaV1Object::decode_field_version_id },
    msgp::FieldDecoder { name: "DataDir", bit: 0, decode: XlMetaV1Object::decode_field_data_dir },
]);
