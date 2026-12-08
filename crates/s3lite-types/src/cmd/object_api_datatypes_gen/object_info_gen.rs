//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/object-api-datatypes_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::object_api_datatypes::ObjectInfo;
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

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
        output = msgp::append_wire_time(output, self.mod_time.clone());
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
        output = msgp::append_wire_time(output, self.restore_expires.clone());
        output = msgp::append_string(output, "RestoreOngoing");
        output = msgp::append_bool(output, self.restore_ongoing);
        output = msgp::append_string(output, "ContentType");
        output = msgp::append_string(output, &self.content_type);
        output = msgp::append_string(output, "ContentEncoding");
        output = msgp::append_string(output, &self.content_encoding);
        output = msgp::append_string(output, "Expires");
        output = msgp::append_wire_time(output, self.expires.clone());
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
        output = msgp::append_wire_time(output, self.acc_time.clone());
        output = msgp::append_string(output, "Legacy");
        output = msgp::append_bool(output, self.legacy);
        output = msgp::append_string(output, "VersionPurgeStatusInternal");
        output = msgp::append_string(output, &self.version_purge_status_internal);
        output = msgp::append_string(output, "VersionPurgeStatus");
        output = msgp::append_string(output, &self.version_purge_status.0);
        output = msgp::append_string(output, "NumVersions");
        output = msgp::append_int(output, self.num_versions as i64);
        output = msgp::append_string(output, "SuccessorModTime");
        output = msgp::append_wire_time(output, self.successor_mod_time.clone());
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
        msgp::wrap(msgp::read_value_into(bytes, &mut self.mod_time, msgp::read_wire_time_bytes), &["ModTime"])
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
        msgp::wrap(msgp::read_value_into(bytes, &mut self.restore_expires, msgp::read_wire_time_bytes), &["RestoreExpires"])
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
        msgp::wrap(msgp::read_value_into(bytes, &mut self.expires, msgp::read_wire_time_bytes), &["Expires"])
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
        msgp::wrap(msgp::read_value_into(bytes, &mut self.acc_time, msgp::read_wire_time_bytes), &["AccTime"])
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
        msgp::wrap(msgp::read_value_into(bytes, &mut self.successor_mod_time, msgp::read_wire_time_bytes), &["SuccessorModTime"])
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
