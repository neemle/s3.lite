//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/object-api-datatypes_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::object_api_datatypes::PartInfo;
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

impl PartInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 10);
        output = msgp::append_string(output, "PartNumber");
        output = msgp::append_int(output, self.part_number as i64);
        output = msgp::append_string(output, "LastModified");
        output = msgp::append_wire_time(output, self.last_modified.clone());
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
        msgp::wrap(msgp::read_value_into(bytes, &mut self.last_modified, msgp::read_wire_time_bytes), &["LastModified"])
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
