//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/metacache-set_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::metacache_set::ListPathOptions;
use s3lite_types::prelude::Result;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_msgp as msgp;

impl ListPathOptions {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 19);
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
        output = msgp::append_string(output, &self.id);
        output = msgp::append_string(output, "Bucket");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "BaseDir");
        output = msgp::append_string(output, &self.base_dir);
        output = msgp::append_string(output, "Prefix");
        output = msgp::append_string(output, &self.prefix);
        output = msgp::append_string(output, "FilterPrefix");
        output = msgp::append_string(output, &self.filter_prefix);
        output = msgp::append_string(output, "Marker");
        output = msgp::append_string(output, &self.marker);
        output = msgp::append_string(output, "Limit");
        output = msgp::append_int(output, self.limit as i64);
        output = msgp::append_string(output, "AskDisks");
        output = msgp::append_string(output, &self.ask_disks);
        output = msgp::append_string(output, "InclDeleted");
        output = msgp::append_bool(output, self.incl_deleted);
        output = msgp::append_string(output, "Recursive");
        output = msgp::append_bool(output, self.recursive);
        output = msgp::append_string(output, "Separator");
        output = msgp::append_string(output, &self.separator);
        output
    }

    fn encode_fields_2(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "Create");
        output = msgp::append_bool(output, self.create);
        output = msgp::append_string(output, "IncludeDirectories");
        output = msgp::append_bool(output, self.include_directories);
        output = msgp::append_string(output, "Transient");
        output = msgp::append_bool(output, self.transient);
        output = msgp::append_string(output, "Versioned");
        output = msgp::append_bool(output, self.versioned);
        output = msgp::append_string(output, "V1");
        output = msgp::append_bool(output, self.v1);
        output = msgp::append_string(output, "StopDiskAtLimit");
        output = msgp::append_bool(output, self.stop_disk_at_limit);
        output = msgp::append_string(output, "pool");
        output = msgp::append_int(output, self.pool as i64);
        output = msgp::append_string(output, "set");
        output = msgp::append_int(output, self.set as i64);
        output
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, LIST_PATH_OPTIONS_FIELDS)
    }

    fn decode_field_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.id, msgp::read_string_bytes), &["ID"])
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    fn decode_field_base_dir<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.base_dir, msgp::read_string_bytes), &["BaseDir"])
    }

    fn decode_field_prefix<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.prefix, msgp::read_string_bytes), &["Prefix"])
    }

    fn decode_field_filter_prefix<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.filter_prefix, msgp::read_string_bytes), &["FilterPrefix"])
    }

    fn decode_field_marker<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.marker, msgp::read_string_bytes), &["Marker"])
    }

    fn decode_field_limit<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.limit, msgp::read_int_bytes), &["Limit"])
    }

    fn decode_field_ask_disks<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.ask_disks, msgp::read_string_bytes), &["AskDisks"])
    }

    fn decode_field_incl_deleted<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.incl_deleted, msgp::read_bool_bytes), &["InclDeleted"])
    }

    fn decode_field_recursive<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.recursive, msgp::read_bool_bytes), &["Recursive"])
    }

    fn decode_field_separator<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.separator, msgp::read_string_bytes), &["Separator"])
    }

    fn decode_field_create<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.create, msgp::read_bool_bytes), &["Create"])
    }

    fn decode_field_include_directories<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.include_directories, msgp::read_bool_bytes), &["IncludeDirectories"])
    }

    fn decode_field_transient<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.transient, msgp::read_bool_bytes), &["Transient"])
    }

    fn decode_field_versioned<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.versioned, msgp::read_bool_bytes), &["Versioned"])
    }

    fn decode_field_v1<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.v1, msgp::read_bool_bytes), &["V1"])
    }

    fn decode_field_stop_disk_at_limit<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.stop_disk_at_limit, msgp::read_bool_bytes), &["StopDiskAtLimit"])
    }

    fn decode_field_pool<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.pool, msgp::read_int_bytes), &["pool"])
    }

    fn decode_field_set<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.set, msgp::read_int_bytes), &["set"])
    }
}

const LIST_PATH_OPTIONS_FIELDS: &[msgp::FieldDecoder<ListPathOptions>] = &[
    msgp::FieldDecoder { name: "ID", bit: 0, decode: ListPathOptions::decode_field_id },
    msgp::FieldDecoder { name: "Bucket", bit: 0, decode: ListPathOptions::decode_field_bucket },
    msgp::FieldDecoder { name: "BaseDir", bit: 0, decode: ListPathOptions::decode_field_base_dir },
    msgp::FieldDecoder { name: "Prefix", bit: 0, decode: ListPathOptions::decode_field_prefix },
    msgp::FieldDecoder { name: "FilterPrefix", bit: 0, decode: ListPathOptions::decode_field_filter_prefix },
    msgp::FieldDecoder { name: "Marker", bit: 0, decode: ListPathOptions::decode_field_marker },
    msgp::FieldDecoder { name: "Limit", bit: 0, decode: ListPathOptions::decode_field_limit },
    msgp::FieldDecoder { name: "AskDisks", bit: 0, decode: ListPathOptions::decode_field_ask_disks },
    msgp::FieldDecoder { name: "InclDeleted", bit: 0, decode: ListPathOptions::decode_field_incl_deleted },
    msgp::FieldDecoder { name: "Recursive", bit: 0, decode: ListPathOptions::decode_field_recursive },
    msgp::FieldDecoder { name: "Separator", bit: 0, decode: ListPathOptions::decode_field_separator },
    msgp::FieldDecoder { name: "Create", bit: 0, decode: ListPathOptions::decode_field_create },
    msgp::FieldDecoder { name: "IncludeDirectories", bit: 0, decode: ListPathOptions::decode_field_include_directories },
    msgp::FieldDecoder { name: "Transient", bit: 0, decode: ListPathOptions::decode_field_transient },
    msgp::FieldDecoder { name: "Versioned", bit: 0, decode: ListPathOptions::decode_field_versioned },
    msgp::FieldDecoder { name: "V1", bit: 0, decode: ListPathOptions::decode_field_v1 },
    msgp::FieldDecoder { name: "StopDiskAtLimit", bit: 0, decode: ListPathOptions::decode_field_stop_disk_at_limit },
    msgp::FieldDecoder { name: "pool", bit: 0, decode: ListPathOptions::decode_field_pool },
    msgp::FieldDecoder { name: "set", bit: 0, decode: ListPathOptions::decode_field_set },
];
