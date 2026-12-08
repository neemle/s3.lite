//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/object-api-datatypes_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::object_api_datatypes::{ListObjectsV2Info, ListPartsInfo, MultipartInfo};
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

impl ListObjectsV2Info {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 5);
        output = msgp::append_string(output, "IsTruncated");
        output = msgp::append_bool(output, self.is_truncated);
        output = msgp::append_string(output, "ContinuationToken");
        output = msgp::append_string(output, &self.continuation_token);
        output = msgp::append_string(output, "NextContinuationToken");
        output = msgp::append_string(output, &self.next_continuation_token);
        output = msgp::append_string(output, "Objects");
        output = msgp::append_array_with(output, self.objects.iter(), |output, item| item.encode_msg(output));
        output = msgp::append_string(output, "Prefixes");
        output = msgp::append_array_with(output, self.prefixes.iter(), |output, item| msgp::append_string(output, item));
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, LIST_OBJECTS_V2_INFO_FIELDS)
    }

    fn decode_field_is_truncated<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.is_truncated, msgp::read_bool_bytes), &["IsTruncated"])
    }

    fn decode_field_continuation_token<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.continuation_token, msgp::read_string_bytes), &["ContinuationToken"])
    }

    fn decode_field_next_continuation_token<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.next_continuation_token, msgp::read_string_bytes), &["NextContinuationToken"])
    }

    fn decode_field_objects<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.objects, |bytes, slot| slot.unmarshal_msg(bytes)), &["Objects"])
    }

    fn decode_field_prefixes<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.prefixes, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["Prefixes"])
    }
}

const LIST_OBJECTS_V2_INFO_FIELDS: &[msgp::FieldDecoder<ListObjectsV2Info>] = &[
    msgp::FieldDecoder { name: "IsTruncated", bit: 0, decode: ListObjectsV2Info::decode_field_is_truncated },
    msgp::FieldDecoder { name: "ContinuationToken", bit: 0, decode: ListObjectsV2Info::decode_field_continuation_token },
    msgp::FieldDecoder { name: "NextContinuationToken", bit: 0, decode: ListObjectsV2Info::decode_field_next_continuation_token },
    msgp::FieldDecoder { name: "Objects", bit: 0, decode: ListObjectsV2Info::decode_field_objects },
    msgp::FieldDecoder { name: "Prefixes", bit: 0, decode: ListObjectsV2Info::decode_field_prefixes },
];

impl ListPartsInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 12);
        output = self.encode_fields_1(output);
        output = self.encode_fields_2(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    fn encode_fields_1(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "Bucket");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "Object");
        output = msgp::append_string(output, &self.object);
        output = msgp::append_string(output, "UploadID");
        output = msgp::append_string(output, &self.upload_id);
        output = msgp::append_string(output, "StorageClass");
        output = msgp::append_string(output, &self.storage_class);
        output = msgp::append_string(output, "PartNumberMarker");
        output = msgp::append_int(output, self.part_number_marker as i64);
        output = msgp::append_string(output, "NextPartNumberMarker");
        output = msgp::append_int(output, self.next_part_number_marker as i64);
        output = msgp::append_string(output, "MaxParts");
        output = msgp::append_int(output, self.max_parts as i64);
        output = msgp::append_string(output, "IsTruncated");
        output = msgp::append_bool(output, self.is_truncated);
        output = msgp::append_string(output, "Parts");
        output = msgp::append_array_with(output, self.parts.iter(), |output, item| item.encode_msg(output));
        output = msgp::append_string(output, "UserDefined");
        output = msgp::append_map_with(output, self.user_defined.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_string(output, value));
        output = msgp::append_string(output, "ChecksumAlgorithm");
        output = msgp::append_string(output, &self.checksum_algorithm);
        output
    }

    fn encode_fields_2(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "ChecksumType");
        output = msgp::append_string(output, &self.checksum_type);
        output
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, LIST_PARTS_INFO_FIELDS)
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    fn decode_field_object<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.object, msgp::read_string_bytes), &["Object"])
    }

    fn decode_field_upload_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.upload_id, msgp::read_string_bytes), &["UploadID"])
    }

    fn decode_field_storage_class<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.storage_class, msgp::read_string_bytes), &["StorageClass"])
    }

    fn decode_field_part_number_marker<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.part_number_marker, msgp::read_int_bytes), &["PartNumberMarker"])
    }

    fn decode_field_next_part_number_marker<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.next_part_number_marker, msgp::read_int_bytes), &["NextPartNumberMarker"])
    }

    fn decode_field_max_parts<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.max_parts, msgp::read_int_bytes), &["MaxParts"])
    }

    fn decode_field_is_truncated<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.is_truncated, msgp::read_bool_bytes), &["IsTruncated"])
    }

    fn decode_field_parts<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.parts, |bytes, slot| slot.unmarshal_msg(bytes)), &["Parts"])
    }

    fn decode_field_user_defined<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.user_defined, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["UserDefined"])
    }

    fn decode_field_checksum_algorithm<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.checksum_algorithm, msgp::read_string_bytes), &["ChecksumAlgorithm"])
    }

    fn decode_field_checksum_type<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.checksum_type, msgp::read_string_bytes), &["ChecksumType"])
    }
}

const LIST_PARTS_INFO_FIELDS: &[msgp::FieldDecoder<ListPartsInfo>] = &[
    msgp::FieldDecoder { name: "Bucket", bit: 0, decode: ListPartsInfo::decode_field_bucket },
    msgp::FieldDecoder { name: "Object", bit: 0, decode: ListPartsInfo::decode_field_object },
    msgp::FieldDecoder { name: "UploadID", bit: 0, decode: ListPartsInfo::decode_field_upload_id },
    msgp::FieldDecoder { name: "StorageClass", bit: 0, decode: ListPartsInfo::decode_field_storage_class },
    msgp::FieldDecoder { name: "PartNumberMarker", bit: 0, decode: ListPartsInfo::decode_field_part_number_marker },
    msgp::FieldDecoder { name: "NextPartNumberMarker", bit: 0, decode: ListPartsInfo::decode_field_next_part_number_marker },
    msgp::FieldDecoder { name: "MaxParts", bit: 0, decode: ListPartsInfo::decode_field_max_parts },
    msgp::FieldDecoder { name: "IsTruncated", bit: 0, decode: ListPartsInfo::decode_field_is_truncated },
    msgp::FieldDecoder { name: "Parts", bit: 0, decode: ListPartsInfo::decode_field_parts },
    msgp::FieldDecoder { name: "UserDefined", bit: 0, decode: ListPartsInfo::decode_field_user_defined },
    msgp::FieldDecoder { name: "ChecksumAlgorithm", bit: 0, decode: ListPartsInfo::decode_field_checksum_algorithm },
    msgp::FieldDecoder { name: "ChecksumType", bit: 0, decode: ListPartsInfo::decode_field_checksum_type },
];

impl MultipartInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 5);
        output = msgp::append_string(output, "Bucket");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "Object");
        output = msgp::append_string(output, &self.object);
        output = msgp::append_string(output, "UploadID");
        output = msgp::append_string(output, &self.upload_id);
        output = msgp::append_string(output, "Initiated");
        output = msgp::append_wire_time(output, self.initiated.clone());
        output = msgp::append_string(output, "UserDefined");
        output = msgp::append_map_with(output, self.user_defined.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_string(output, value));
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, MULTIPART_INFO_FIELDS)
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    fn decode_field_object<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.object, msgp::read_string_bytes), &["Object"])
    }

    fn decode_field_upload_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.upload_id, msgp::read_string_bytes), &["UploadID"])
    }

    fn decode_field_initiated<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.initiated, msgp::read_wire_time_bytes), &["Initiated"])
    }

    fn decode_field_user_defined<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.user_defined, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["UserDefined"])
    }
}

const MULTIPART_INFO_FIELDS: &[msgp::FieldDecoder<MultipartInfo>] = &[
    msgp::FieldDecoder { name: "Bucket", bit: 0, decode: MultipartInfo::decode_field_bucket },
    msgp::FieldDecoder { name: "Object", bit: 0, decode: MultipartInfo::decode_field_object },
    msgp::FieldDecoder { name: "UploadID", bit: 0, decode: MultipartInfo::decode_field_upload_id },
    msgp::FieldDecoder { name: "Initiated", bit: 0, decode: MultipartInfo::decode_field_initiated },
    msgp::FieldDecoder { name: "UserDefined", bit: 0, decode: MultipartInfo::decode_field_user_defined },
];
