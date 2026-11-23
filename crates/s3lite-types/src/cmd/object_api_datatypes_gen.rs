//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/object-api-datatypes_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::object_api_datatypes::{
    BackendType, BucketInfo, CompleteMultipartUpload, CompletePart, DeletedObjectInfo,
    ListMultipartsInfo, ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info, ListPartsInfo,
    MultipartInfo, NewMultipartUploadResult, ObjectInfo, PartInfo, ReplicateObjectInfo,
    TransitionedObject,
};
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

pub fn backend_type_marshal_msg(value: &BackendType, bytes: Vec<u8>) -> Result<Vec<u8>> {
    let output = bytes;
    Ok(msgp::append_int(output, *value as i64))
}

pub fn backend_type_unmarshal_msg<'a>(value: &mut BackendType, bytes: &'a [u8]) -> Result<&'a [u8]> {
    msgp::wrap(msgp::read_value_into(bytes, value, msgp::read_int_bytes), &["BackendType"])
}

impl BucketInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 5);
        output = msgp::append_string(output, "Name");
        output = msgp::append_string(output, &self.name);
        output = msgp::append_string(output, "Created");
        output = msgp::append_go_time(output, self.created.clone());
        output = msgp::append_string(output, "Deleted");
        output = msgp::append_go_time(output, self.deleted.clone());
        output = msgp::append_string(output, "Versioning");
        output = msgp::append_bool(output, self.versioning);
        output = msgp::append_string(output, "ObjectLocking");
        output = msgp::append_bool(output, self.object_locking);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BUCKET_INFO_FIELDS)
    }

    fn decode_field_name<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.name, msgp::read_string_bytes), &["Name"])
    }

    fn decode_field_created<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.created, msgp::read_go_time_bytes), &["Created"])
    }

    fn decode_field_deleted<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.deleted, msgp::read_go_time_bytes), &["Deleted"])
    }

    fn decode_field_versioning<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.versioning, msgp::read_bool_bytes), &["Versioning"])
    }

    fn decode_field_object_locking<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.object_locking, msgp::read_bool_bytes), &["ObjectLocking"])
    }
}

const BUCKET_INFO_FIELDS: &[msgp::FieldDecoder<BucketInfo>] = &[
    msgp::FieldDecoder { name: "Name", bit: 0, decode: BucketInfo::decode_field_name },
    msgp::FieldDecoder { name: "Created", bit: 0, decode: BucketInfo::decode_field_created },
    msgp::FieldDecoder { name: "Deleted", bit: 0, decode: BucketInfo::decode_field_deleted },
    msgp::FieldDecoder { name: "Versioning", bit: 0, decode: BucketInfo::decode_field_versioning },
    msgp::FieldDecoder { name: "ObjectLocking", bit: 0, decode: BucketInfo::decode_field_object_locking },
];

impl CompleteMultipartUpload {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 1);
        output = msgp::append_string(output, "Parts");
        output = msgp::append_array_with(output, self.parts.iter(), |output, item| item.encode_msg(output));
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, COMPLETE_MULTIPART_UPLOAD_FIELDS)
    }

    fn decode_field_parts<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.parts, |bytes, slot| slot.unmarshal_msg(bytes)), &["Parts"])
    }
}

const COMPLETE_MULTIPART_UPLOAD_FIELDS: &[msgp::FieldDecoder<CompleteMultipartUpload>] = &[
    msgp::FieldDecoder { name: "Parts", bit: 0, decode: CompleteMultipartUpload::decode_field_parts },
];

impl CompletePart {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 8);
        output = msgp::append_string(output, "PartNumber");
        output = msgp::append_int(output, self.part_number as i64);
        output = msgp::append_string(output, "ETag");
        output = msgp::append_string(output, &self.e_tag);
        output = msgp::append_string(output, "Size");
        output = msgp::append_int64(output, self.size as i64);
        output = msgp::append_string(output, "ChecksumCRC32");
        output = msgp::append_string(output, &self.checksum_crc32);
        output = msgp::append_string(output, "ChecksumCRC32C");
        output = msgp::append_string(output, &self.checksum_crc32_c);
        output = msgp::append_string(output, "ChecksumSHA1");
        output = msgp::append_string(output, &self.checksum_sha1);
        output = msgp::append_string(output, "ChecksumSHA256");
        output = msgp::append_string(output, &self.checksum_sha256);
        output = msgp::append_string(output, "ChecksumCRC64NVME");
        output = msgp::append_string(output, &self.checksum_crc64_nvme);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, COMPLETE_PART_FIELDS)
    }

    fn decode_field_part_number<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.part_number, msgp::read_int_bytes), &["PartNumber"])
    }

    fn decode_field_e_tag<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.e_tag, msgp::read_string_bytes), &["ETag"])
    }

    fn decode_field_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.size, msgp::read_int64_bytes), &["Size"])
    }

    fn decode_field_checksum_crc32<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.checksum_crc32, msgp::read_string_bytes), &["ChecksumCRC32"])
    }

    fn decode_field_checksum_crc32_c<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.checksum_crc32_c, msgp::read_string_bytes), &["ChecksumCRC32C"])
    }

    fn decode_field_checksum_sha1<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.checksum_sha1, msgp::read_string_bytes), &["ChecksumSHA1"])
    }

    fn decode_field_checksum_sha256<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.checksum_sha256, msgp::read_string_bytes), &["ChecksumSHA256"])
    }

    fn decode_field_checksum_crc64_nvme<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.checksum_crc64_nvme, msgp::read_string_bytes), &["ChecksumCRC64NVME"])
    }
}

const COMPLETE_PART_FIELDS: &[msgp::FieldDecoder<CompletePart>] = &[
    msgp::FieldDecoder { name: "PartNumber", bit: 0, decode: CompletePart::decode_field_part_number },
    msgp::FieldDecoder { name: "ETag", bit: 0, decode: CompletePart::decode_field_e_tag },
    msgp::FieldDecoder { name: "Size", bit: 0, decode: CompletePart::decode_field_size },
    msgp::FieldDecoder { name: "ChecksumCRC32", bit: 0, decode: CompletePart::decode_field_checksum_crc32 },
    msgp::FieldDecoder { name: "ChecksumCRC32C", bit: 0, decode: CompletePart::decode_field_checksum_crc32_c },
    msgp::FieldDecoder { name: "ChecksumSHA1", bit: 0, decode: CompletePart::decode_field_checksum_sha1 },
    msgp::FieldDecoder { name: "ChecksumSHA256", bit: 0, decode: CompletePart::decode_field_checksum_sha256 },
    msgp::FieldDecoder { name: "ChecksumCRC64NVME", bit: 0, decode: CompletePart::decode_field_checksum_crc64_nvme },
];

impl DeletedObjectInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 5);
        output = msgp::append_string(output, "Bucket");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "Name");
        output = msgp::append_string(output, &self.name);
        output = msgp::append_string(output, "ModTime");
        output = msgp::append_go_time(output, self.mod_time.clone());
        output = msgp::append_string(output, "VersionID");
        output = msgp::append_string(output, &self.version_id);
        output = msgp::append_string(output, "IsLatest");
        output = msgp::append_bool(output, self.is_latest);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, DELETED_OBJECT_INFO_FIELDS)
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    fn decode_field_name<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.name, msgp::read_string_bytes), &["Name"])
    }

    fn decode_field_mod_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.mod_time, msgp::read_go_time_bytes), &["ModTime"])
    }

    fn decode_field_version_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version_id, msgp::read_string_bytes), &["VersionID"])
    }

    fn decode_field_is_latest<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.is_latest, msgp::read_bool_bytes), &["IsLatest"])
    }
}

const DELETED_OBJECT_INFO_FIELDS: &[msgp::FieldDecoder<DeletedObjectInfo>] = &[
    msgp::FieldDecoder { name: "Bucket", bit: 0, decode: DeletedObjectInfo::decode_field_bucket },
    msgp::FieldDecoder { name: "Name", bit: 0, decode: DeletedObjectInfo::decode_field_name },
    msgp::FieldDecoder { name: "ModTime", bit: 0, decode: DeletedObjectInfo::decode_field_mod_time },
    msgp::FieldDecoder { name: "VersionID", bit: 0, decode: DeletedObjectInfo::decode_field_version_id },
    msgp::FieldDecoder { name: "IsLatest", bit: 0, decode: DeletedObjectInfo::decode_field_is_latest },
];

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
        output = msgp::append_go_time(output, self.initiated.clone());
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
        msgp::wrap(msgp::read_value_into(bytes, &mut self.initiated, msgp::read_go_time_bytes), &["Initiated"])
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

impl ObjectInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 33);
        output = self.encode_fields_1(output);
        output = self.encode_fields_2(output);
        output = self.encode_fields_3(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    fn encode_fields_1(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "Bucket");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "Name");
        output = msgp::append_string(output, &self.name);
        output = msgp::append_string(output, "ModTime");
        output = msgp::append_go_time(output, self.mod_time.clone());
        output = msgp::append_string(output, "Size");
        output = msgp::append_int64(output, self.size as i64);
        output = msgp::append_string(output, "ActualSize");
        output = msgp::append_option_with(output, self.actual_size.as_ref(), |output, value| msgp::append_int64(output, *value as i64));
        output = msgp::append_string(output, "IsDir");
        output = msgp::append_bool(output, self.is_dir);
        output = msgp::append_string(output, "ETag");
        output = msgp::append_string(output, &self.e_tag);
        output = msgp::append_string(output, "VersionID");
        output = msgp::append_string(output, &self.version_id);
        output = msgp::append_string(output, "IsLatest");
        output = msgp::append_bool(output, self.is_latest);
        output = msgp::append_string(output, "DeleteMarker");
        output = msgp::append_bool(output, self.delete_marker);
        output = msgp::append_string(output, "TransitionedObject");
        output = self.transitioned_object.encode_msg(output);
        output
    }

    fn encode_fields_2(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "RestoreExpires");
        output = msgp::append_go_time(output, self.restore_expires.clone());
        output = msgp::append_string(output, "RestoreOngoing");
        output = msgp::append_bool(output, self.restore_ongoing);
        output = msgp::append_string(output, "ContentType");
        output = msgp::append_string(output, &self.content_type);
        output = msgp::append_string(output, "ContentEncoding");
        output = msgp::append_string(output, &self.content_encoding);
        output = msgp::append_string(output, "Expires");
        output = msgp::append_go_time(output, self.expires.clone());
        output = msgp::append_string(output, "CacheControl");
        output = msgp::append_string(output, &self.cache_control);
        output = msgp::append_string(output, "StorageClass");
        output = msgp::append_string(output, &self.storage_class);
        output = msgp::append_string(output, "ReplicationStatusInternal");
        output = msgp::append_string(output, &self.replication_status_internal);
        output = msgp::append_string(output, "ReplicationStatus");
        output = msgp::append_string(output, &self.replication_status.0);
        output = msgp::append_string(output, "UserDefined");
        output = msgp::append_map_with(output, self.user_defined.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_string(output, value));
        output = msgp::append_string(output, "UserTags");
        output = msgp::append_string(output, &self.user_tags);
        output
    }

    fn encode_fields_3(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "Parts");
        output = msgp::append_array_with(output, self.parts.iter(), |output, item| item.encode_msg(output));
        output = msgp::append_string(output, "AccTime");
        output = msgp::append_go_time(output, self.acc_time.clone());
        output = msgp::append_string(output, "Legacy");
        output = msgp::append_bool(output, self.legacy);
        output = msgp::append_string(output, "VersionPurgeStatusInternal");
        output = msgp::append_string(output, &self.version_purge_status_internal);
        output = msgp::append_string(output, "VersionPurgeStatus");
        output = msgp::append_string(output, &self.version_purge_status.0);
        output = msgp::append_string(output, "NumVersions");
        output = msgp::append_int(output, self.num_versions as i64);
        output = msgp::append_string(output, "SuccessorModTime");
        output = msgp::append_go_time(output, self.successor_mod_time.clone());
        output = msgp::append_string(output, "Checksum");
        output = msgp::append_bytes(output, &self.checksum[..]);
        output = msgp::append_string(output, "Inlined");
        output = msgp::append_bool(output, self.inlined);
        output = msgp::append_string(output, "DataBlocks");
        output = msgp::append_int(output, self.data_blocks as i64);
        output = msgp::append_string(output, "ParityBlocks");
        output = msgp::append_int(output, self.parity_blocks as i64);
        output
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, OBJECT_INFO_FIELDS)
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    fn decode_field_name<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.name, msgp::read_string_bytes), &["Name"])
    }

    fn decode_field_mod_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.mod_time, msgp::read_go_time_bytes), &["ModTime"])
    }

    fn decode_field_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.size, msgp::read_int64_bytes), &["Size"])
    }

    fn decode_field_actual_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.actual_size, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_int64_bytes)), &["ActualSize"])
    }

    fn decode_field_is_dir<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.is_dir, msgp::read_bool_bytes), &["IsDir"])
    }

    fn decode_field_e_tag<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.e_tag, msgp::read_string_bytes), &["ETag"])
    }

    fn decode_field_version_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version_id, msgp::read_string_bytes), &["VersionID"])
    }

    fn decode_field_is_latest<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.is_latest, msgp::read_bool_bytes), &["IsLatest"])
    }

    fn decode_field_delete_marker<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.delete_marker, msgp::read_bool_bytes), &["DeleteMarker"])
    }

    fn decode_field_transitioned_object<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.transitioned_object.unmarshal_msg(bytes), &["TransitionedObject"])
    }

    fn decode_field_restore_expires<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.restore_expires, msgp::read_go_time_bytes), &["RestoreExpires"])
    }

    fn decode_field_restore_ongoing<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.restore_ongoing, msgp::read_bool_bytes), &["RestoreOngoing"])
    }

    fn decode_field_content_type<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.content_type, msgp::read_string_bytes), &["ContentType"])
    }

    fn decode_field_content_encoding<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.content_encoding, msgp::read_string_bytes), &["ContentEncoding"])
    }

    fn decode_field_expires<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.expires, msgp::read_go_time_bytes), &["Expires"])
    }

    fn decode_field_cache_control<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.cache_control, msgp::read_string_bytes), &["CacheControl"])
    }

    fn decode_field_storage_class<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.storage_class, msgp::read_string_bytes), &["StorageClass"])
    }

    fn decode_field_replication_status_internal<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replication_status_internal, msgp::read_string_bytes), &["ReplicationStatusInternal"])
    }

    fn decode_field_replication_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replication_status.0, msgp::read_string_bytes), &["ReplicationStatus"])
    }

    fn decode_field_user_defined<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.user_defined, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["UserDefined"])
    }

    fn decode_field_user_tags<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.user_tags, msgp::read_string_bytes), &["UserTags"])
    }

    fn decode_field_parts<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.parts, |bytes, slot| slot.unmarshal_msg(bytes)), &["Parts"])
    }

    fn decode_field_acc_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.acc_time, msgp::read_go_time_bytes), &["AccTime"])
    }

    fn decode_field_legacy<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.legacy, msgp::read_bool_bytes), &["Legacy"])
    }

    fn decode_field_version_purge_status_internal<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version_purge_status_internal, msgp::read_string_bytes), &["VersionPurgeStatusInternal"])
    }

    fn decode_field_version_purge_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version_purge_status.0, msgp::read_string_bytes), &["VersionPurgeStatus"])
    }

    fn decode_field_num_versions<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.num_versions, msgp::read_int_bytes), &["NumVersions"])
    }

    fn decode_field_successor_mod_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.successor_mod_time, msgp::read_go_time_bytes), &["SuccessorModTime"])
    }

    fn decode_field_checksum<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.checksum, msgp::read_bytes_bytes), &["Checksum"])
    }

    fn decode_field_inlined<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.inlined, msgp::read_bool_bytes), &["Inlined"])
    }

    fn decode_field_data_blocks<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.data_blocks, msgp::read_int_bytes), &["DataBlocks"])
    }

    fn decode_field_parity_blocks<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.parity_blocks, msgp::read_int_bytes), &["ParityBlocks"])
    }
}

const OBJECT_INFO_FIELDS: &[msgp::FieldDecoder<ObjectInfo>] = &[
    msgp::FieldDecoder { name: "Bucket", bit: 0, decode: ObjectInfo::decode_field_bucket },
    msgp::FieldDecoder { name: "Name", bit: 0, decode: ObjectInfo::decode_field_name },
    msgp::FieldDecoder { name: "ModTime", bit: 0, decode: ObjectInfo::decode_field_mod_time },
    msgp::FieldDecoder { name: "Size", bit: 0, decode: ObjectInfo::decode_field_size },
    msgp::FieldDecoder { name: "ActualSize", bit: 0, decode: ObjectInfo::decode_field_actual_size },
    msgp::FieldDecoder { name: "IsDir", bit: 0, decode: ObjectInfo::decode_field_is_dir },
    msgp::FieldDecoder { name: "ETag", bit: 0, decode: ObjectInfo::decode_field_e_tag },
    msgp::FieldDecoder { name: "VersionID", bit: 0, decode: ObjectInfo::decode_field_version_id },
    msgp::FieldDecoder { name: "IsLatest", bit: 0, decode: ObjectInfo::decode_field_is_latest },
    msgp::FieldDecoder { name: "DeleteMarker", bit: 0, decode: ObjectInfo::decode_field_delete_marker },
    msgp::FieldDecoder { name: "TransitionedObject", bit: 0, decode: ObjectInfo::decode_field_transitioned_object },
    msgp::FieldDecoder { name: "RestoreExpires", bit: 0, decode: ObjectInfo::decode_field_restore_expires },
    msgp::FieldDecoder { name: "RestoreOngoing", bit: 0, decode: ObjectInfo::decode_field_restore_ongoing },
    msgp::FieldDecoder { name: "ContentType", bit: 0, decode: ObjectInfo::decode_field_content_type },
    msgp::FieldDecoder { name: "ContentEncoding", bit: 0, decode: ObjectInfo::decode_field_content_encoding },
    msgp::FieldDecoder { name: "Expires", bit: 0, decode: ObjectInfo::decode_field_expires },
    msgp::FieldDecoder { name: "CacheControl", bit: 0, decode: ObjectInfo::decode_field_cache_control },
    msgp::FieldDecoder { name: "StorageClass", bit: 0, decode: ObjectInfo::decode_field_storage_class },
    msgp::FieldDecoder { name: "ReplicationStatusInternal", bit: 0, decode: ObjectInfo::decode_field_replication_status_internal },
    msgp::FieldDecoder { name: "ReplicationStatus", bit: 0, decode: ObjectInfo::decode_field_replication_status },
    msgp::FieldDecoder { name: "UserDefined", bit: 0, decode: ObjectInfo::decode_field_user_defined },
    msgp::FieldDecoder { name: "UserTags", bit: 0, decode: ObjectInfo::decode_field_user_tags },
    msgp::FieldDecoder { name: "Parts", bit: 0, decode: ObjectInfo::decode_field_parts },
    msgp::FieldDecoder { name: "AccTime", bit: 0, decode: ObjectInfo::decode_field_acc_time },
    msgp::FieldDecoder { name: "Legacy", bit: 0, decode: ObjectInfo::decode_field_legacy },
    msgp::FieldDecoder { name: "VersionPurgeStatusInternal", bit: 0, decode: ObjectInfo::decode_field_version_purge_status_internal },
    msgp::FieldDecoder { name: "VersionPurgeStatus", bit: 0, decode: ObjectInfo::decode_field_version_purge_status },
    msgp::FieldDecoder { name: "NumVersions", bit: 0, decode: ObjectInfo::decode_field_num_versions },
    msgp::FieldDecoder { name: "SuccessorModTime", bit: 0, decode: ObjectInfo::decode_field_successor_mod_time },
    msgp::FieldDecoder { name: "Checksum", bit: 0, decode: ObjectInfo::decode_field_checksum },
    msgp::FieldDecoder { name: "Inlined", bit: 0, decode: ObjectInfo::decode_field_inlined },
    msgp::FieldDecoder { name: "DataBlocks", bit: 0, decode: ObjectInfo::decode_field_data_blocks },
    msgp::FieldDecoder { name: "ParityBlocks", bit: 0, decode: ObjectInfo::decode_field_parity_blocks },
];

impl PartInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 10);
        output = msgp::append_string(output, "PartNumber");
        output = msgp::append_int(output, self.part_number as i64);
        output = msgp::append_string(output, "LastModified");
        output = msgp::append_go_time(output, self.last_modified.clone());
        output = msgp::append_string(output, "ETag");
        output = msgp::append_string(output, &self.e_tag);
        output = msgp::append_string(output, "Size");
        output = msgp::append_int64(output, self.size as i64);
        output = msgp::append_string(output, "ActualSize");
        output = msgp::append_int64(output, self.actual_size as i64);
        output = msgp::append_string(output, "ChecksumCRC32");
        output = msgp::append_string(output, &self.checksum_crc32);
        output = msgp::append_string(output, "ChecksumCRC32C");
        output = msgp::append_string(output, &self.checksum_crc32_c);
        output = msgp::append_string(output, "ChecksumSHA1");
        output = msgp::append_string(output, &self.checksum_sha1);
        output = msgp::append_string(output, "ChecksumSHA256");
        output = msgp::append_string(output, &self.checksum_sha256);
        output = msgp::append_string(output, "ChecksumCRC64NVME");
        output = msgp::append_string(output, &self.checksum_crc64_nvme);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, PART_INFO_FIELDS)
    }

    fn decode_field_part_number<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.part_number, msgp::read_int_bytes), &["PartNumber"])
    }

    fn decode_field_last_modified<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.last_modified, msgp::read_go_time_bytes), &["LastModified"])
    }

    fn decode_field_e_tag<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.e_tag, msgp::read_string_bytes), &["ETag"])
    }

    fn decode_field_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.size, msgp::read_int64_bytes), &["Size"])
    }

    fn decode_field_actual_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.actual_size, msgp::read_int64_bytes), &["ActualSize"])
    }

    fn decode_field_checksum_crc32<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.checksum_crc32, msgp::read_string_bytes), &["ChecksumCRC32"])
    }

    fn decode_field_checksum_crc32_c<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.checksum_crc32_c, msgp::read_string_bytes), &["ChecksumCRC32C"])
    }

    fn decode_field_checksum_sha1<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.checksum_sha1, msgp::read_string_bytes), &["ChecksumSHA1"])
    }

    fn decode_field_checksum_sha256<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.checksum_sha256, msgp::read_string_bytes), &["ChecksumSHA256"])
    }

    fn decode_field_checksum_crc64_nvme<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.checksum_crc64_nvme, msgp::read_string_bytes), &["ChecksumCRC64NVME"])
    }
}

const PART_INFO_FIELDS: &[msgp::FieldDecoder<PartInfo>] = &[
    msgp::FieldDecoder { name: "PartNumber", bit: 0, decode: PartInfo::decode_field_part_number },
    msgp::FieldDecoder { name: "LastModified", bit: 0, decode: PartInfo::decode_field_last_modified },
    msgp::FieldDecoder { name: "ETag", bit: 0, decode: PartInfo::decode_field_e_tag },
    msgp::FieldDecoder { name: "Size", bit: 0, decode: PartInfo::decode_field_size },
    msgp::FieldDecoder { name: "ActualSize", bit: 0, decode: PartInfo::decode_field_actual_size },
    msgp::FieldDecoder { name: "ChecksumCRC32", bit: 0, decode: PartInfo::decode_field_checksum_crc32 },
    msgp::FieldDecoder { name: "ChecksumCRC32C", bit: 0, decode: PartInfo::decode_field_checksum_crc32_c },
    msgp::FieldDecoder { name: "ChecksumSHA1", bit: 0, decode: PartInfo::decode_field_checksum_sha1 },
    msgp::FieldDecoder { name: "ChecksumSHA256", bit: 0, decode: PartInfo::decode_field_checksum_sha256 },
    msgp::FieldDecoder { name: "ChecksumCRC64NVME", bit: 0, decode: PartInfo::decode_field_checksum_crc64_nvme },
];

impl ReplicateObjectInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 26);
        output = self.encode_fields_1(output);
        output = self.encode_fields_2(output);
        output = self.encode_fields_3(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    fn encode_fields_1(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "Name");
        output = msgp::append_string(output, &self.name);
        output = msgp::append_string(output, "Bucket");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "VersionID");
        output = msgp::append_string(output, &self.version_id);
        output = msgp::append_string(output, "ETag");
        output = msgp::append_string(output, &self.e_tag);
        output = msgp::append_string(output, "Size");
        output = msgp::append_int64(output, self.size as i64);
        output = msgp::append_string(output, "ActualSize");
        output = msgp::append_int64(output, self.actual_size as i64);
        output = msgp::append_string(output, "ModTime");
        output = msgp::append_go_time(output, self.mod_time.clone());
        output = msgp::append_string(output, "UserTags");
        output = msgp::append_string(output, &self.user_tags);
        output = msgp::append_string(output, "SSEC");
        output = msgp::append_bool(output, self.ssec);
        output = msgp::append_string(output, "ReplicationStatus");
        output = msgp::append_string(output, &self.replication_status.0);
        output = msgp::append_string(output, "ReplicationStatusInternal");
        output = msgp::append_string(output, &self.replication_status_internal);
        output
    }

    fn encode_fields_2(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "VersionPurgeStatusInternal");
        output = msgp::append_string(output, &self.version_purge_status_internal);
        output = msgp::append_string(output, "VersionPurgeStatus");
        output = msgp::append_string(output, &self.version_purge_status.0);
        output = msgp::append_string(output, "ReplicationState");
        output = self.replication_state.encode_msg(output);
        output = msgp::append_string(output, "DeleteMarker");
        output = msgp::append_bool(output, self.delete_marker);
        output = msgp::append_string(output, "OpType");
        output = msgp::append_int32(output, self.op_type.0 as i32);
        output = msgp::append_string(output, "EventType");
        output = msgp::append_string(output, &self.event_type);
        output = msgp::append_string(output, "RetryCount");
        output = msgp::append_uint32(output, self.retry_count as u32);
        output = msgp::append_string(output, "ResetID");
        output = msgp::append_string(output, &self.reset_id);
        output = msgp::append_string(output, "Dsc");
        output = self.dsc.encode_msg(output);
        output = msgp::append_string(output, "ExistingObjResync");
        output = self.existing_obj_resync.encode_msg(output);
        output = msgp::append_string(output, "TargetArn");
        output = msgp::append_string(output, &self.target_arn);
        output
    }

    fn encode_fields_3(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "TargetStatuses");
        output = msgp::append_map_with(output, self.target_statuses.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_string(output, &value.0));
        output = msgp::append_string(output, "TargetPurgeStatuses");
        output = msgp::append_map_with(output, self.target_purge_statuses.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_string(output, &value.0));
        output = msgp::append_string(output, "ReplicationTimestamp");
        output = msgp::append_go_time(output, self.replication_timestamp.clone());
        output = msgp::append_string(output, "Checksum");
        output = msgp::append_bytes(output, &self.checksum[..]);
        output
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, REPLICATE_OBJECT_INFO_FIELDS)
    }

    fn decode_field_name<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.name, msgp::read_string_bytes), &["Name"])
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    fn decode_field_version_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version_id, msgp::read_string_bytes), &["VersionID"])
    }

    fn decode_field_e_tag<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.e_tag, msgp::read_string_bytes), &["ETag"])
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

    fn decode_field_user_tags<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.user_tags, msgp::read_string_bytes), &["UserTags"])
    }

    fn decode_field_ssec<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.ssec, msgp::read_bool_bytes), &["SSEC"])
    }

    fn decode_field_replication_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replication_status.0, msgp::read_string_bytes), &["ReplicationStatus"])
    }

    fn decode_field_replication_status_internal<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replication_status_internal, msgp::read_string_bytes), &["ReplicationStatusInternal"])
    }

    fn decode_field_version_purge_status_internal<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version_purge_status_internal, msgp::read_string_bytes), &["VersionPurgeStatusInternal"])
    }

    fn decode_field_version_purge_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version_purge_status.0, msgp::read_string_bytes), &["VersionPurgeStatus"])
    }

    fn decode_field_replication_state<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.replication_state.unmarshal_msg(bytes), &["ReplicationState"])
    }

    fn decode_field_delete_marker<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.delete_marker, msgp::read_bool_bytes), &["DeleteMarker"])
    }

    fn decode_field_op_type<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.op_type.0, msgp::read_int32_bytes), &["OpType"])
    }

    fn decode_field_event_type<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.event_type, msgp::read_string_bytes), &["EventType"])
    }

    fn decode_field_retry_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.retry_count, msgp::read_uint32_bytes), &["RetryCount"])
    }

    fn decode_field_reset_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.reset_id, msgp::read_string_bytes), &["ResetID"])
    }

    fn decode_field_dsc<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.dsc.unmarshal_msg(bytes), &["Dsc"])
    }

    fn decode_field_existing_obj_resync<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.existing_obj_resync.unmarshal_msg(bytes), &["ExistingObjResync"])
    }

    fn decode_field_target_arn<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.target_arn, msgp::read_string_bytes), &["TargetArn"])
    }

    fn decode_field_target_statuses<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.target_statuses, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, &mut slot.0, msgp::read_string_bytes)), &["TargetStatuses"])
    }

    fn decode_field_target_purge_statuses<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.target_purge_statuses, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, &mut slot.0, msgp::read_string_bytes)), &["TargetPurgeStatuses"])
    }

    fn decode_field_replication_timestamp<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replication_timestamp, msgp::read_go_time_bytes), &["ReplicationTimestamp"])
    }

    fn decode_field_checksum<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.checksum, msgp::read_bytes_bytes), &["Checksum"])
    }
}

const REPLICATE_OBJECT_INFO_FIELDS: &[msgp::FieldDecoder<ReplicateObjectInfo>] = &[
    msgp::FieldDecoder { name: "Name", bit: 0, decode: ReplicateObjectInfo::decode_field_name },
    msgp::FieldDecoder { name: "Bucket", bit: 0, decode: ReplicateObjectInfo::decode_field_bucket },
    msgp::FieldDecoder { name: "VersionID", bit: 0, decode: ReplicateObjectInfo::decode_field_version_id },
    msgp::FieldDecoder { name: "ETag", bit: 0, decode: ReplicateObjectInfo::decode_field_e_tag },
    msgp::FieldDecoder { name: "Size", bit: 0, decode: ReplicateObjectInfo::decode_field_size },
    msgp::FieldDecoder { name: "ActualSize", bit: 0, decode: ReplicateObjectInfo::decode_field_actual_size },
    msgp::FieldDecoder { name: "ModTime", bit: 0, decode: ReplicateObjectInfo::decode_field_mod_time },
    msgp::FieldDecoder { name: "UserTags", bit: 0, decode: ReplicateObjectInfo::decode_field_user_tags },
    msgp::FieldDecoder { name: "SSEC", bit: 0, decode: ReplicateObjectInfo::decode_field_ssec },
    msgp::FieldDecoder { name: "ReplicationStatus", bit: 0, decode: ReplicateObjectInfo::decode_field_replication_status },
    msgp::FieldDecoder { name: "ReplicationStatusInternal", bit: 0, decode: ReplicateObjectInfo::decode_field_replication_status_internal },
    msgp::FieldDecoder { name: "VersionPurgeStatusInternal", bit: 0, decode: ReplicateObjectInfo::decode_field_version_purge_status_internal },
    msgp::FieldDecoder { name: "VersionPurgeStatus", bit: 0, decode: ReplicateObjectInfo::decode_field_version_purge_status },
    msgp::FieldDecoder { name: "ReplicationState", bit: 0, decode: ReplicateObjectInfo::decode_field_replication_state },
    msgp::FieldDecoder { name: "DeleteMarker", bit: 0, decode: ReplicateObjectInfo::decode_field_delete_marker },
    msgp::FieldDecoder { name: "OpType", bit: 0, decode: ReplicateObjectInfo::decode_field_op_type },
    msgp::FieldDecoder { name: "EventType", bit: 0, decode: ReplicateObjectInfo::decode_field_event_type },
    msgp::FieldDecoder { name: "RetryCount", bit: 0, decode: ReplicateObjectInfo::decode_field_retry_count },
    msgp::FieldDecoder { name: "ResetID", bit: 0, decode: ReplicateObjectInfo::decode_field_reset_id },
    msgp::FieldDecoder { name: "Dsc", bit: 0, decode: ReplicateObjectInfo::decode_field_dsc },
    msgp::FieldDecoder { name: "ExistingObjResync", bit: 0, decode: ReplicateObjectInfo::decode_field_existing_obj_resync },
    msgp::FieldDecoder { name: "TargetArn", bit: 0, decode: ReplicateObjectInfo::decode_field_target_arn },
    msgp::FieldDecoder { name: "TargetStatuses", bit: 0, decode: ReplicateObjectInfo::decode_field_target_statuses },
    msgp::FieldDecoder { name: "TargetPurgeStatuses", bit: 0, decode: ReplicateObjectInfo::decode_field_target_purge_statuses },
    msgp::FieldDecoder { name: "ReplicationTimestamp", bit: 0, decode: ReplicateObjectInfo::decode_field_replication_timestamp },
    msgp::FieldDecoder { name: "Checksum", bit: 0, decode: ReplicateObjectInfo::decode_field_checksum },
];

impl TransitionedObject {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 5);
        output = msgp::append_string(output, "Name");
        output = msgp::append_string(output, &self.name);
        output = msgp::append_string(output, "VersionID");
        output = msgp::append_string(output, &self.version_id);
        output = msgp::append_string(output, "Tier");
        output = msgp::append_string(output, &self.tier);
        output = msgp::append_string(output, "FreeVersion");
        output = msgp::append_bool(output, self.free_version);
        output = msgp::append_string(output, "Status");
        output = msgp::append_string(output, &self.status);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, TRANSITIONED_OBJECT_FIELDS)
    }

    fn decode_field_name<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.name, msgp::read_string_bytes), &["Name"])
    }

    fn decode_field_version_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version_id, msgp::read_string_bytes), &["VersionID"])
    }

    fn decode_field_tier<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.tier, msgp::read_string_bytes), &["Tier"])
    }

    fn decode_field_free_version<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.free_version, msgp::read_bool_bytes), &["FreeVersion"])
    }

    fn decode_field_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.status, msgp::read_string_bytes), &["Status"])
    }
}

const TRANSITIONED_OBJECT_FIELDS: &[msgp::FieldDecoder<TransitionedObject>] = &[
    msgp::FieldDecoder { name: "Name", bit: 0, decode: TransitionedObject::decode_field_name },
    msgp::FieldDecoder { name: "VersionID", bit: 0, decode: TransitionedObject::decode_field_version_id },
    msgp::FieldDecoder { name: "Tier", bit: 0, decode: TransitionedObject::decode_field_tier },
    msgp::FieldDecoder { name: "FreeVersion", bit: 0, decode: TransitionedObject::decode_field_free_version },
    msgp::FieldDecoder { name: "Status", bit: 0, decode: TransitionedObject::decode_field_status },
];
