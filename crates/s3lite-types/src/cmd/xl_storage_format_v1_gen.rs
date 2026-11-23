//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/xl-storage-format-v1_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::xl_storage_format_v1::{
    ChecksumInfo, ErasureInfo, ObjectPartInfo, StatInfo, XlMetaV1Object, XlMetaV1ObjectSrv,
};
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

impl ChecksumInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "PartNumber");
        output = msgp::append_int(output, self.part_number as i64);
        output = msgp::append_string(output, "Algorithm");
        output = msgp::append_uint(output, self.algorithm.0 as u64);
        output = msgp::append_string(output, "Hash");
        output = msgp::append_bytes(output, &self.hash[..]);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, CHECKSUM_INFO_FIELDS)
    }

    fn decode_field_part_number<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.part_number, msgp::read_int_bytes), &["PartNumber"])
    }

    fn decode_field_algorithm<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.algorithm.0, msgp::read_uint_bytes), &["Algorithm"])
    }

    fn decode_field_hash<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.hash, msgp::read_bytes_bytes), &["Hash"])
    }
}

const CHECKSUM_INFO_FIELDS: &[msgp::FieldDecoder<ChecksumInfo>] = &[
    msgp::FieldDecoder { name: "PartNumber", bit: 0, decode: ChecksumInfo::decode_field_part_number },
    msgp::FieldDecoder { name: "Algorithm", bit: 0, decode: ChecksumInfo::decode_field_algorithm },
    msgp::FieldDecoder { name: "Hash", bit: 0, decode: ChecksumInfo::decode_field_hash },
];

impl ErasureInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 7);
        output = msgp::append_string(output, "Algorithm");
        output = msgp::append_string(output, &self.algorithm);
        output = msgp::append_string(output, "DataBlocks");
        output = msgp::append_int(output, self.data_blocks as i64);
        output = msgp::append_string(output, "ParityBlocks");
        output = msgp::append_int(output, self.parity_blocks as i64);
        output = msgp::append_string(output, "BlockSize");
        output = msgp::append_int64(output, self.block_size as i64);
        output = msgp::append_string(output, "Index");
        output = msgp::append_int(output, self.index as i64);
        output = msgp::append_string(output, "Distribution");
        output = msgp::append_array_with(output, self.distribution.iter(), |output, item| msgp::append_int(output, *item as i64));
        output = msgp::append_string(output, "Checksums");
        output = msgp::append_array_with(output, self.checksums.iter(), |output, item| item.encode_msg(output));
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, ERASURE_INFO_FIELDS)
    }

    fn decode_field_algorithm<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.algorithm, msgp::read_string_bytes), &["Algorithm"])
    }

    fn decode_field_data_blocks<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.data_blocks, msgp::read_int_bytes), &["DataBlocks"])
    }

    fn decode_field_parity_blocks<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.parity_blocks, msgp::read_int_bytes), &["ParityBlocks"])
    }

    fn decode_field_block_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.block_size, msgp::read_int64_bytes), &["BlockSize"])
    }

    fn decode_field_index<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.index, msgp::read_int_bytes), &["Index"])
    }

    fn decode_field_distribution<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.distribution, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_int_bytes)), &["Distribution"])
    }

    fn decode_field_checksums<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.checksums, |bytes, slot| slot.unmarshal_msg(bytes)), &["Checksums"])
    }
}

const ERASURE_INFO_FIELDS: &[msgp::FieldDecoder<ErasureInfo>] = &[
    msgp::FieldDecoder { name: "Algorithm", bit: 0, decode: ErasureInfo::decode_field_algorithm },
    msgp::FieldDecoder { name: "DataBlocks", bit: 0, decode: ErasureInfo::decode_field_data_blocks },
    msgp::FieldDecoder { name: "ParityBlocks", bit: 0, decode: ErasureInfo::decode_field_parity_blocks },
    msgp::FieldDecoder { name: "BlockSize", bit: 0, decode: ErasureInfo::decode_field_block_size },
    msgp::FieldDecoder { name: "Index", bit: 0, decode: ErasureInfo::decode_field_index },
    msgp::FieldDecoder { name: "Distribution", bit: 0, decode: ErasureInfo::decode_field_distribution },
    msgp::FieldDecoder { name: "Checksums", bit: 0, decode: ErasureInfo::decode_field_checksums },
];

impl ObjectPartInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, self.wire_field_count());
        output = msgp::append_string(output, "e");
        output = msgp::append_string(output, &self.e_tag);
        output = msgp::append_string(output, "n");
        output = msgp::append_int(output, self.number as i64);
        output = msgp::append_string(output, "s");
        output = msgp::append_int64(output, self.size as i64);
        output = msgp::append_string(output, "as");
        output = msgp::append_int64(output, self.actual_size as i64);
        output = msgp::append_string(output, "mt");
        output = msgp::append_go_time(output, self.mod_time.clone());
        if !self.index.is_empty() {
            output = msgp::append_string(output, "i");
            output = msgp::append_bytes(output, &self.index[..]);
        }
        if let Some(value) = self.checksums.as_ref() {
            output = msgp::append_string(output, "crc");
            output = msgp::append_map_with(output, value.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_string(output, value));
        }
        if !self.error.is_empty() {
            output = msgp::append_string(output, "err");
            output = msgp::append_string(output, &self.error);
        }
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    fn wire_field_count(&self) -> u32 {
        let omitted = [self.index.is_empty(), self.checksums.is_none(), self.error.is_empty()];
        8 - omitted.iter().filter(|flag| **flag).count() as u32
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (rest, seen) = msgp::read_map_fields_masked(self, bytes, OBJECT_PART_INFO_FIELDS)?;
        self.clear_omitted_fields_1(seen);
        Ok(rest)
    }

    fn clear_omitted_fields_1(&mut self, seen: u32) {
        msgp::clear_unless_seen(seen, 0x1, &mut self.index);
        msgp::clear_unless_seen(seen, 0x2, &mut self.checksums);
        msgp::clear_unless_seen(seen, 0x4, &mut self.error);
    }

    fn decode_field_e_tag<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.e_tag, msgp::read_string_bytes), &["ETag"])
    }

    fn decode_field_number<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.number, msgp::read_int_bytes), &["Number"])
    }

    fn decode_field_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.size, msgp::read_int64_bytes), &["Size"])
    }

    fn decode_field_actual_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.actual_size, msgp::read_int64_bytes), &["ActualSize"])
    }

    fn decode_field_mod_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.mod_time, msgp::read_go_time_bytes), &["ModTime"])
    }

    fn decode_field_index<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.index, msgp::read_bytes_bytes), &["Index"])
    }

    fn decode_field_checksums<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_some_into(bytes, &mut self.checksums, |bytes, slot| msgp::read_map_into(bytes, slot, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes))), &["Checksums"])
    }

    fn decode_field_error<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.error, msgp::read_string_bytes), &["Error"])
    }
}

const OBJECT_PART_INFO_FIELDS: &[msgp::FieldDecoder<ObjectPartInfo>] = &[
    msgp::FieldDecoder { name: "e", bit: 0, decode: ObjectPartInfo::decode_field_e_tag },
    msgp::FieldDecoder { name: "n", bit: 0, decode: ObjectPartInfo::decode_field_number },
    msgp::FieldDecoder { name: "s", bit: 0, decode: ObjectPartInfo::decode_field_size },
    msgp::FieldDecoder { name: "as", bit: 0, decode: ObjectPartInfo::decode_field_actual_size },
    msgp::FieldDecoder { name: "mt", bit: 0, decode: ObjectPartInfo::decode_field_mod_time },
    msgp::FieldDecoder { name: "i", bit: 0x1, decode: ObjectPartInfo::decode_field_index },
    msgp::FieldDecoder { name: "crc", bit: 0x2, decode: ObjectPartInfo::decode_field_checksums },
    msgp::FieldDecoder { name: "err", bit: 0x4, decode: ObjectPartInfo::decode_field_error },
];

impl StatInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 5);
        output = msgp::append_string(output, "Size");
        output = msgp::append_int64(output, self.size as i64);
        output = msgp::append_string(output, "ModTime");
        output = msgp::append_go_time(output, self.mod_time.clone());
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
        msgp::wrap(msgp::read_value_into(bytes, &mut self.mod_time, msgp::read_go_time_bytes), &["ModTime"])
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
        output = msgp::append_string(output, "Minio");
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
        msgp::read_map_fields(self, bytes, XL_META_V1_OBJECT_FIELDS)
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
        msgp::wrap(self.srv.unmarshal_msg(bytes), &["Minio"])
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

const XL_META_V1_OBJECT_FIELDS: &[msgp::FieldDecoder<XlMetaV1Object>] = &[
    msgp::FieldDecoder { name: "Version", bit: 0, decode: XlMetaV1Object::decode_field_version },
    msgp::FieldDecoder { name: "Format", bit: 0, decode: XlMetaV1Object::decode_field_format },
    msgp::FieldDecoder { name: "Stat", bit: 0, decode: XlMetaV1Object::decode_field_stat },
    msgp::FieldDecoder { name: "Erasure", bit: 0, decode: XlMetaV1Object::decode_field_erasure },
    msgp::FieldDecoder { name: "Minio", bit: 0, decode: XlMetaV1Object::decode_field_srv },
    msgp::FieldDecoder { name: "Meta", bit: 0, decode: XlMetaV1Object::decode_field_meta },
    msgp::FieldDecoder { name: "Parts", bit: 0, decode: XlMetaV1Object::decode_field_parts },
    msgp::FieldDecoder { name: "VersionID", bit: 0, decode: XlMetaV1Object::decode_field_version_id },
    msgp::FieldDecoder { name: "DataDir", bit: 0, decode: XlMetaV1Object::decode_field_data_dir },
];
