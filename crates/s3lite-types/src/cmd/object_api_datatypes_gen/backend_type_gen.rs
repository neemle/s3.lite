//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/object-api-datatypes_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::object_api_datatypes::{
    BackendType, BucketInfo, CompleteMultipartUpload, CompletePart, DeletedObjectInfo,
};
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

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
        output = msgp::append_wire_time(output, self.created.clone());
        output = msgp::append_string(output, "Deleted");
        output = msgp::append_wire_time(output, self.deleted.clone());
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
        msgp::wrap(msgp::read_value_into(bytes, &mut self.created, msgp::read_wire_time_bytes), &["Created"])
    }

    fn decode_field_deleted<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.deleted, msgp::read_wire_time_bytes), &["Deleted"])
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
        output = msgp::append_wire_time(output, self.mod_time.clone());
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
        msgp::wrap(msgp::read_value_into(bytes, &mut self.mod_time, msgp::read_wire_time_bytes), &["ModTime"])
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
