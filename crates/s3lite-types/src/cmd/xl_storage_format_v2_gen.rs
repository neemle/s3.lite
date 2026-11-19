//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/xl-storage-format-v2_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use super::*;

impl ChecksumAlgo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let output = bytes;
        msgp::append_uint8(output, self.0 as u8)
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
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

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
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

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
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

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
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

impl XlMetaV2Object {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, self.wire_field_count());
        output = self.encode_fields_1(output);
        output = self.encode_fields_2(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    fn encode_fields_1(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "ID");
        output = msgp::append_bytes(output, &self.version_id[..]);
        output = msgp::append_string(output, "DDir");
        output = msgp::append_bytes(output, &self.data_dir[..]);
        output = msgp::append_string(output, "EcAlgo");
        output = self.erasure_algorithm.encode_msg(output);
        output = msgp::append_string(output, "EcM");
        output = msgp::append_int(output, self.erasure_m as i64);
        output = msgp::append_string(output, "EcN");
        output = msgp::append_int(output, self.erasure_n as i64);
        output = msgp::append_string(output, "EcBSize");
        output = msgp::append_int64(output, self.erasure_block_size as i64);
        output = msgp::append_string(output, "EcIndex");
        output = msgp::append_int(output, self.erasure_index as i64);
        output = msgp::append_string(output, "EcDist");
        output = msgp::append_array_with(output, self.erasure_dist.iter(), |output, item| msgp::append_uint8(output, *item as u8));
        output = msgp::append_string(output, "CSumAlgo");
        output = self.bitrot_checksum_algo.encode_msg(output);
        output = msgp::append_string(output, "PartNums");
        output = msgp::append_array_with(output, self.part_numbers.iter(), |output, item| msgp::append_int(output, *item as i64));
        output = msgp::append_string(output, "PartETags");
        output = msgp::append_nil_when_with(output, self.part_e_tags.is_nil(), |output| msgp::append_array_with(output, self.part_e_tags.iter(), |output, item| msgp::append_string(output, item)));
        output
    }

    fn encode_fields_2(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "PartSizes");
        output = msgp::append_array_with(output, self.part_sizes.iter(), |output, item| msgp::append_int64(output, *item as i64));
        output = msgp::append_string(output, "PartASizes");
        output = msgp::append_nil_when_with(output, self.part_actual_sizes.is_nil(), |output| msgp::append_array_with(output, self.part_actual_sizes.iter(), |output, item| msgp::append_int64(output, *item as i64)));
        if !self.part_indices.is_nil() {
            output = msgp::append_string(output, "PartIdx");
            output = msgp::append_array_with(output, self.part_indices.iter(), |output, item| msgp::append_bytes(output, &item[..]));
        }
        output = msgp::append_string(output, "Size");
        output = msgp::append_int64(output, self.size as i64);
        output = msgp::append_string(output, "MTime");
        output = msgp::append_int64(output, self.mod_time as i64);
        output = msgp::append_string(output, "MetaSys");
        output = msgp::append_nil_when_with(output, self.meta_sys.is_nil(), |output| msgp::append_map_with(output, self.meta_sys.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_bytes(output, &value[..])));
        output = msgp::append_string(output, "MetaUsr");
        output = msgp::append_nil_when_with(output, self.meta_user.is_nil(), |output| msgp::append_map_with(output, self.meta_user.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_string(output, value)));
        output
    }

    fn wire_field_count(&self) -> u32 {
        let omitted = [self.part_indices.is_nil()];
        18 - omitted.iter().filter(|flag| **flag).count() as u32
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (rest, seen) = msgp::read_map_fields_masked(self, bytes, XL_META_V2_OBJECT_FIELDS)?;
        self.clear_omitted_fields_1(seen);
        Ok(rest)
    }

    fn clear_omitted_fields_1(&mut self, seen: u32) {
        msgp::clear_unless_seen(seen, 0x1, &mut self.part_indices);
    }

    fn decode_field_version_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_exact_bytes(bytes, &mut self.version_id[..]), &["VersionID"])
    }

    fn decode_field_data_dir<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_exact_bytes(bytes, &mut self.data_dir[..]), &["DataDir"])
    }

    fn decode_field_erasure_algorithm<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.erasure_algorithm.unmarshal_msg(bytes), &["ErasureAlgorithm"])
    }

    fn decode_field_erasure_m<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.erasure_m, msgp::read_int_bytes), &["ErasureM"])
    }

    fn decode_field_erasure_n<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.erasure_n, msgp::read_int_bytes), &["ErasureN"])
    }

    fn decode_field_erasure_block_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.erasure_block_size, msgp::read_int64_bytes), &["ErasureBlockSize"])
    }

    fn decode_field_erasure_index<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.erasure_index, msgp::read_int_bytes), &["ErasureIndex"])
    }

    fn decode_field_erasure_dist<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.erasure_dist, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_uint8_bytes)), &["ErasureDist"])
    }

    fn decode_field_bitrot_checksum_algo<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.bitrot_checksum_algo.unmarshal_msg(bytes), &["BitrotChecksumAlgo"])
    }

    fn decode_field_part_numbers<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.part_numbers, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_int_bytes)), &["PartNumbers"])
    }

    fn decode_field_part_e_tags<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_nilable_into(bytes, &mut self.part_e_tags, |bytes, slot| msgp::read_array_into(bytes, slot, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes))), &["PartETags"])
    }

    fn decode_field_part_sizes<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.part_sizes, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_int64_bytes)), &["PartSizes"])
    }

    fn decode_field_part_actual_sizes<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_nilable_into(bytes, &mut self.part_actual_sizes, |bytes, slot| msgp::read_array_into(bytes, slot, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_int64_bytes))), &["PartActualSizes"])
    }

    fn decode_field_part_indices<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut *self.part_indices, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_bytes_bytes)), &["PartIndices"])
    }

    fn decode_field_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.size, msgp::read_int64_bytes), &["Size"])
    }

    fn decode_field_mod_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.mod_time, msgp::read_int64_bytes), &["ModTime"])
    }

    fn decode_field_meta_sys<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_nilable_into(bytes, &mut self.meta_sys, |bytes, slot| msgp::read_map_into(bytes, slot, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_bytes_bytes))), &["MetaSys"])
    }

    fn decode_field_meta_user<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_nilable_into(bytes, &mut self.meta_user, |bytes, slot| msgp::read_map_into(bytes, slot, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes))), &["MetaUser"])
    }
}

const XL_META_V2_OBJECT_FIELDS: &[msgp::FieldDecoder<XlMetaV2Object>] = &[
    msgp::FieldDecoder { name: "ID", bit: 0, decode: XlMetaV2Object::decode_field_version_id },
    msgp::FieldDecoder { name: "DDir", bit: 0, decode: XlMetaV2Object::decode_field_data_dir },
    msgp::FieldDecoder { name: "EcAlgo", bit: 0, decode: XlMetaV2Object::decode_field_erasure_algorithm },
    msgp::FieldDecoder { name: "EcM", bit: 0, decode: XlMetaV2Object::decode_field_erasure_m },
    msgp::FieldDecoder { name: "EcN", bit: 0, decode: XlMetaV2Object::decode_field_erasure_n },
    msgp::FieldDecoder { name: "EcBSize", bit: 0, decode: XlMetaV2Object::decode_field_erasure_block_size },
    msgp::FieldDecoder { name: "EcIndex", bit: 0, decode: XlMetaV2Object::decode_field_erasure_index },
    msgp::FieldDecoder { name: "EcDist", bit: 0, decode: XlMetaV2Object::decode_field_erasure_dist },
    msgp::FieldDecoder { name: "CSumAlgo", bit: 0, decode: XlMetaV2Object::decode_field_bitrot_checksum_algo },
    msgp::FieldDecoder { name: "PartNums", bit: 0, decode: XlMetaV2Object::decode_field_part_numbers },
    msgp::FieldDecoder { name: "PartETags", bit: 0, decode: XlMetaV2Object::decode_field_part_e_tags },
    msgp::FieldDecoder { name: "PartSizes", bit: 0, decode: XlMetaV2Object::decode_field_part_sizes },
    msgp::FieldDecoder { name: "PartASizes", bit: 0, decode: XlMetaV2Object::decode_field_part_actual_sizes },
    msgp::FieldDecoder { name: "PartIdx", bit: 0x1, decode: XlMetaV2Object::decode_field_part_indices },
    msgp::FieldDecoder { name: "Size", bit: 0, decode: XlMetaV2Object::decode_field_size },
    msgp::FieldDecoder { name: "MTime", bit: 0, decode: XlMetaV2Object::decode_field_mod_time },
    msgp::FieldDecoder { name: "MetaSys", bit: 0, decode: XlMetaV2Object::decode_field_meta_sys },
    msgp::FieldDecoder { name: "MetaUsr", bit: 0, decode: XlMetaV2Object::decode_field_meta_user },
];

impl XlMetaV2Version {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, self.wire_field_count());
        output = msgp::append_string(output, "Type");
        output = self.type_.encode_msg(output);
        if self.object_v1.is_some() {
            output = msgp::append_string(output, "V1Obj");
            output = msgp::append_option_with(output, self.object_v1.as_deref(), |output, value| value.encode_msg(output));
        }
        if self.object_v2.is_some() {
            output = msgp::append_string(output, "V2Obj");
            output = msgp::append_option_with(output, self.object_v2.as_deref(), |output, value| value.encode_msg(output));
        }
        if self.delete_marker.is_some() {
            output = msgp::append_string(output, "DelObj");
            output = msgp::append_option_with(output, self.delete_marker.as_deref(), |output, value| value.encode_msg(output));
        }
        output = msgp::append_string(output, "v");
        output = msgp::append_uint64(output, self.written_by_version as u64);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    fn wire_field_count(&self) -> u32 {
        let omitted = [self.object_v1.is_none(), self.object_v2.is_none(), self.delete_marker.is_none()];
        5 - omitted.iter().filter(|flag| **flag).count() as u32
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (rest, seen) = msgp::read_map_fields_masked(self, bytes, XL_META_V2_VERSION_FIELDS)?;
        self.clear_omitted_fields_1(seen);
        Ok(rest)
    }

    fn clear_omitted_fields_1(&mut self, seen: u32) {
        msgp::clear_unless_seen(seen, 0x1, &mut self.object_v1);
        msgp::clear_unless_seen(seen, 0x2, &mut self.object_v2);
        msgp::clear_unless_seen(seen, 0x4, &mut self.delete_marker);
    }

    fn decode_field_type_<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.type_.unmarshal_msg(bytes), &["Type"])
    }

    fn decode_field_object_v1<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_boxed_option_into(bytes, &mut self.object_v1, |bytes, slot| slot.unmarshal_msg(bytes)), &["ObjectV1"])
    }

    fn decode_field_object_v2<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_boxed_option_into(bytes, &mut self.object_v2, |bytes, slot| slot.unmarshal_msg(bytes)), &["ObjectV2"])
    }

    fn decode_field_delete_marker<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_boxed_option_into(bytes, &mut self.delete_marker, |bytes, slot| slot.unmarshal_msg(bytes)), &["DeleteMarker"])
    }

    fn decode_field_written_by_version<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.written_by_version, msgp::read_uint64_bytes), &["WrittenByVersion"])
    }
}

const XL_META_V2_VERSION_FIELDS: &[msgp::FieldDecoder<XlMetaV2Version>] = &[
    msgp::FieldDecoder { name: "Type", bit: 0, decode: XlMetaV2Version::decode_field_type_ },
    msgp::FieldDecoder { name: "V1Obj", bit: 0x1, decode: XlMetaV2Version::decode_field_object_v1 },
    msgp::FieldDecoder { name: "V2Obj", bit: 0x2, decode: XlMetaV2Version::decode_field_object_v2 },
    msgp::FieldDecoder { name: "DelObj", bit: 0x4, decode: XlMetaV2Version::decode_field_delete_marker },
    msgp::FieldDecoder { name: "v", bit: 0, decode: XlMetaV2Version::decode_field_written_by_version },
];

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

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file) =====

// A shallow decoder: reads the data dir of the version object and skips everything else.
impl XlMetaDataDirDecoder {
    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (rest, seen) = msgp::read_map_fields_masked(self, bytes, DATA_DIR_DECODER_FIELDS)?;
        msgp::clear_unless_seen(seen, 0x1, &mut self.object_v2);
        Ok(rest)
    }

    fn decode_object_v2<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let read_object = msgp::read_option_into(bytes, &mut self.object_v2, |bytes, object| msgp::read_map_fields(object, bytes, DATA_DIR_OBJECT_FIELDS));
        msgp::wrap(read_object, &["ObjectV2"])
    }
}

impl XlMetaDataDirDecoderObjectV2 {
    fn decode_data_dir<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_exact_bytes(bytes, &mut self.data_dir[..]), &["ObjectV2", "DataDir"])
    }
}

const DATA_DIR_DECODER_FIELDS: &[msgp::FieldDecoder<XlMetaDataDirDecoder>] = &[msgp::FieldDecoder { name: "V2Obj", bit: 0x1, decode: XlMetaDataDirDecoder::decode_object_v2 }];

const DATA_DIR_OBJECT_FIELDS: &[msgp::FieldDecoder<XlMetaDataDirDecoderObjectV2>] = &[msgp::FieldDecoder { name: "DDir", bit: 0, decode: XlMetaDataDirDecoderObjectV2::decode_data_dir }];
