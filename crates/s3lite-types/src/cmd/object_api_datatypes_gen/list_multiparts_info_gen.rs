//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/object-api-datatypes_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::object_api_datatypes::{ListMultipartsInfo, ListObjectVersionsInfo, ListObjectsInfo};
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

impl ListMultipartsInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 11);
        output = msgp::append_string(output, "KeyMarker");
        output = msgp::append_string(output, &self.key_marker);
        output = msgp::append_string(output, "UploadIDMarker");
        output = msgp::append_string(output, &self.upload_id_marker);
        output = msgp::append_string(output, "NextKeyMarker");
        output = msgp::append_string(output, &self.next_key_marker);
        output = msgp::append_string(output, "NextUploadIDMarker");
        output = msgp::append_string(output, &self.next_upload_id_marker);
        output = msgp::append_string(output, "MaxUploads");
        output = msgp::append_int(output, self.max_uploads as i64);
        output = msgp::append_string(output, "IsTruncated");
        output = msgp::append_bool(output, self.is_truncated);
        output = msgp::append_string(output, "Uploads");
        output = msgp::append_array_with(output, self.uploads.iter(), |output, item| item.encode_msg(output));
        output = msgp::append_string(output, "Prefix");
        output = msgp::append_string(output, &self.prefix);
        output = msgp::append_string(output, "Delimiter");
        output = msgp::append_string(output, &self.delimiter);
        output = msgp::append_string(output, "CommonPrefixes");
        output = msgp::append_array_with(output, self.common_prefixes.iter(), |output, item| msgp::append_string(output, item));
        output = msgp::append_string(output, "EncodingType");
        output = msgp::append_string(output, &self.encoding_type);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, LIST_MULTIPARTS_INFO_FIELDS)
    }

    fn decode_field_key_marker<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.key_marker, msgp::read_string_bytes), &["KeyMarker"])
    }

    fn decode_field_upload_id_marker<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.upload_id_marker, msgp::read_string_bytes), &["UploadIDMarker"])
    }

    fn decode_field_next_key_marker<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.next_key_marker, msgp::read_string_bytes), &["NextKeyMarker"])
    }

    fn decode_field_next_upload_id_marker<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.next_upload_id_marker, msgp::read_string_bytes), &["NextUploadIDMarker"])
    }

    fn decode_field_max_uploads<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.max_uploads, msgp::read_int_bytes), &["MaxUploads"])
    }

    fn decode_field_is_truncated<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.is_truncated, msgp::read_bool_bytes), &["IsTruncated"])
    }

    fn decode_field_uploads<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.uploads, |bytes, slot| slot.unmarshal_msg(bytes)), &["Uploads"])
    }

    fn decode_field_prefix<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.prefix, msgp::read_string_bytes), &["Prefix"])
    }

    fn decode_field_delimiter<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.delimiter, msgp::read_string_bytes), &["Delimiter"])
    }

    fn decode_field_common_prefixes<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.common_prefixes, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["CommonPrefixes"])
    }

    fn decode_field_encoding_type<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.encoding_type, msgp::read_string_bytes), &["EncodingType"])
    }
}

const LIST_MULTIPARTS_INFO_FIELDS: &[msgp::FieldDecoder<ListMultipartsInfo>] = &[
    msgp::FieldDecoder { name: "KeyMarker", bit: 0, decode: ListMultipartsInfo::decode_field_key_marker },
    msgp::FieldDecoder { name: "UploadIDMarker", bit: 0, decode: ListMultipartsInfo::decode_field_upload_id_marker },
    msgp::FieldDecoder { name: "NextKeyMarker", bit: 0, decode: ListMultipartsInfo::decode_field_next_key_marker },
    msgp::FieldDecoder { name: "NextUploadIDMarker", bit: 0, decode: ListMultipartsInfo::decode_field_next_upload_id_marker },
    msgp::FieldDecoder { name: "MaxUploads", bit: 0, decode: ListMultipartsInfo::decode_field_max_uploads },
    msgp::FieldDecoder { name: "IsTruncated", bit: 0, decode: ListMultipartsInfo::decode_field_is_truncated },
    msgp::FieldDecoder { name: "Uploads", bit: 0, decode: ListMultipartsInfo::decode_field_uploads },
    msgp::FieldDecoder { name: "Prefix", bit: 0, decode: ListMultipartsInfo::decode_field_prefix },
    msgp::FieldDecoder { name: "Delimiter", bit: 0, decode: ListMultipartsInfo::decode_field_delimiter },
    msgp::FieldDecoder { name: "CommonPrefixes", bit: 0, decode: ListMultipartsInfo::decode_field_common_prefixes },
    msgp::FieldDecoder { name: "EncodingType", bit: 0, decode: ListMultipartsInfo::decode_field_encoding_type },
];

impl ListObjectVersionsInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 5);
        output = msgp::append_string(output, "IsTruncated");
        output = msgp::append_bool(output, self.is_truncated);
        output = msgp::append_string(output, "NextMarker");
        output = msgp::append_string(output, &self.next_marker);
        output = msgp::append_string(output, "NextVersionIDMarker");
        output = msgp::append_string(output, &self.next_version_id_marker);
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
        msgp::read_map_fields(self, bytes, LIST_OBJECT_VERSIONS_INFO_FIELDS)
    }

    fn decode_field_is_truncated<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.is_truncated, msgp::read_bool_bytes), &["IsTruncated"])
    }

    fn decode_field_next_marker<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.next_marker, msgp::read_string_bytes), &["NextMarker"])
    }

    fn decode_field_next_version_id_marker<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.next_version_id_marker, msgp::read_string_bytes), &["NextVersionIDMarker"])
    }

    fn decode_field_objects<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.objects, |bytes, slot| slot.unmarshal_msg(bytes)), &["Objects"])
    }

    fn decode_field_prefixes<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.prefixes, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["Prefixes"])
    }
}

const LIST_OBJECT_VERSIONS_INFO_FIELDS: &[msgp::FieldDecoder<ListObjectVersionsInfo>] = &[
    msgp::FieldDecoder { name: "IsTruncated", bit: 0, decode: ListObjectVersionsInfo::decode_field_is_truncated },
    msgp::FieldDecoder { name: "NextMarker", bit: 0, decode: ListObjectVersionsInfo::decode_field_next_marker },
    msgp::FieldDecoder { name: "NextVersionIDMarker", bit: 0, decode: ListObjectVersionsInfo::decode_field_next_version_id_marker },
    msgp::FieldDecoder { name: "Objects", bit: 0, decode: ListObjectVersionsInfo::decode_field_objects },
    msgp::FieldDecoder { name: "Prefixes", bit: 0, decode: ListObjectVersionsInfo::decode_field_prefixes },
];

impl ListObjectsInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 4);
        output = msgp::append_string(output, "IsTruncated");
        output = msgp::append_bool(output, self.is_truncated);
        output = msgp::append_string(output, "NextMarker");
        output = msgp::append_string(output, &self.next_marker);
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
        msgp::read_map_fields(self, bytes, LIST_OBJECTS_INFO_FIELDS)
    }

    fn decode_field_is_truncated<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.is_truncated, msgp::read_bool_bytes), &["IsTruncated"])
    }

    fn decode_field_next_marker<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.next_marker, msgp::read_string_bytes), &["NextMarker"])
    }

    fn decode_field_objects<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.objects, |bytes, slot| slot.unmarshal_msg(bytes)), &["Objects"])
    }

    fn decode_field_prefixes<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.prefixes, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["Prefixes"])
    }
}

const LIST_OBJECTS_INFO_FIELDS: &[msgp::FieldDecoder<ListObjectsInfo>] = &[
    msgp::FieldDecoder { name: "IsTruncated", bit: 0, decode: ListObjectsInfo::decode_field_is_truncated },
    msgp::FieldDecoder { name: "NextMarker", bit: 0, decode: ListObjectsInfo::decode_field_next_marker },
    msgp::FieldDecoder { name: "Objects", bit: 0, decode: ListObjectsInfo::decode_field_objects },
    msgp::FieldDecoder { name: "Prefixes", bit: 0, decode: ListObjectsInfo::decode_field_prefixes },
];
