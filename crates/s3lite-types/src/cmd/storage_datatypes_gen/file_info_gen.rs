//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/storage-datatypes_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::storage_datatypes::FileInfo;
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

impl FileInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_array_header(bytes, 28);
        output = self.encode_fields_1(output);
        output = self.encode_fields_2(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    fn encode_fields_1(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, &self.volume);
        output = msgp::append_string(output, &self.name);
        output = msgp::append_string(output, &self.version_id);
        output = msgp::append_bool(output, self.is_latest);
        output = msgp::append_bool(output, self.deleted);
        output = msgp::append_string(output, &self.transition_status);
        output = msgp::append_string(output, &self.transitioned_obj_name);
        output = msgp::append_string(output, &self.transition_tier);
        output = msgp::append_string(output, &self.transition_version_id);
        output = msgp::append_bool(output, self.expire_restored);
        output = msgp::append_string(output, &self.data_dir);
        output = msgp::append_bool(output, self.xlv1);
        output = msgp::append_wire_time(output, self.mod_time.clone());
        output = msgp::append_int64(output, self.size as i64);
        output = msgp::append_uint32(output, self.mode as u32);
        output = msgp::append_uint64(output, self.written_by_version as u64);
        output = msgp::append_map_with(output, self.metadata.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_string(output, value));
        output = msgp::append_array_with(output, self.parts.iter(), |output, item| item.encode_msg(output));
        output = self.erasure.encode_msg(output);
        output = msgp::append_bool(output, self.mark_deleted);
        output = self.replication_state.encode_msg(output);
        output = msgp::append_option_or_with(output, self.data.as_ref(), |output| msgp::append_nil(output), |output, value| msgp::append_bytes(output, &value[..]));
        output
    }

    fn encode_fields_2(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_int(output, self.num_versions as i64);
        output = msgp::append_wire_time(output, self.successor_mod_time.clone());
        output = msgp::append_bool(output, self.fresh);
        output = msgp::append_int(output, self.idx as i64);
        output = msgp::append_option_or_with(output, self.checksum.as_ref(), |output| msgp::append_nil(output), |output, value| msgp::append_bytes(output, &value[..]));
        output = msgp::append_bool(output, self.versioned);
        output
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut bytes = msgp::read_tuple_header(bytes, 28)?;
        bytes = self.decode_fields_1(bytes)?;
        bytes = self.decode_fields_2(bytes)?;
        Ok(bytes)
    }

    fn decode_fields_1<'a>(&mut self, mut bytes: &'a [u8]) -> Result<&'a [u8]> {
        bytes = self.decode_field_volume(bytes)?;
        bytes = self.decode_field_name(bytes)?;
        bytes = self.decode_field_version_id(bytes)?;
        bytes = self.decode_field_is_latest(bytes)?;
        bytes = self.decode_field_deleted(bytes)?;
        bytes = self.decode_field_transition_status(bytes)?;
        bytes = self.decode_field_transitioned_obj_name(bytes)?;
        bytes = self.decode_field_transition_tier(bytes)?;
        bytes = self.decode_field_transition_version_id(bytes)?;
        bytes = self.decode_field_expire_restored(bytes)?;
        bytes = self.decode_field_data_dir(bytes)?;
        bytes = self.decode_field_xlv1(bytes)?;
        bytes = self.decode_field_mod_time(bytes)?;
        bytes = self.decode_field_size(bytes)?;
        bytes = self.decode_field_mode(bytes)?;
        bytes = self.decode_field_written_by_version(bytes)?;
        bytes = self.decode_field_metadata(bytes)?;
        bytes = self.decode_field_parts(bytes)?;
        bytes = self.decode_field_erasure(bytes)?;
        bytes = self.decode_field_mark_deleted(bytes)?;
        Ok(bytes)
    }

    fn decode_fields_2<'a>(&mut self, mut bytes: &'a [u8]) -> Result<&'a [u8]> {
        bytes = self.decode_field_replication_state(bytes)?;
        bytes = self.decode_field_data(bytes)?;
        bytes = self.decode_field_num_versions(bytes)?;
        bytes = self.decode_field_successor_mod_time(bytes)?;
        bytes = self.decode_field_fresh(bytes)?;
        bytes = self.decode_field_idx(bytes)?;
        bytes = self.decode_field_checksum(bytes)?;
        bytes = self.decode_field_versioned(bytes)?;
        Ok(bytes)
    }

    fn decode_field_volume<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.volume, msgp::read_string_bytes), &["Volume"])
    }

    fn decode_field_name<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.name, msgp::read_string_bytes), &["Name"])
    }

    fn decode_field_version_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version_id, msgp::read_string_bytes), &["VersionID"])
    }

    fn decode_field_is_latest<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.is_latest, msgp::read_bool_bytes), &["IsLatest"])
    }

    fn decode_field_deleted<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.deleted, msgp::read_bool_bytes), &["Deleted"])
    }

    fn decode_field_transition_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.transition_status, msgp::read_string_bytes), &["TransitionStatus"])
    }

    fn decode_field_transitioned_obj_name<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.transitioned_obj_name, msgp::read_string_bytes), &["TransitionedObjName"])
    }

    fn decode_field_transition_tier<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.transition_tier, msgp::read_string_bytes), &["TransitionTier"])
    }

    fn decode_field_transition_version_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.transition_version_id, msgp::read_string_bytes), &["TransitionVersionID"])
    }

    fn decode_field_expire_restored<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.expire_restored, msgp::read_bool_bytes), &["ExpireRestored"])
    }

    fn decode_field_data_dir<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.data_dir, msgp::read_string_bytes), &["DataDir"])
    }

    fn decode_field_xlv1<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.xlv1, msgp::read_bool_bytes), &["XLV1"])
    }

    fn decode_field_mod_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.mod_time, msgp::read_wire_time_bytes), &["ModTime"])
    }

    fn decode_field_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.size, msgp::read_int64_bytes), &["Size"])
    }

    fn decode_field_mode<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.mode, msgp::read_uint32_bytes), &["Mode"])
    }

    fn decode_field_written_by_version<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.written_by_version, msgp::read_uint64_bytes), &["WrittenByVersion"])
    }

    fn decode_field_metadata<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.metadata, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["Metadata"])
    }

    fn decode_field_parts<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.parts, |bytes, slot| slot.unmarshal_msg(bytes)), &["Parts"])
    }

    fn decode_field_erasure<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.erasure.unmarshal_msg(bytes), &["Erasure"])
    }

    fn decode_field_mark_deleted<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.mark_deleted, msgp::read_bool_bytes), &["MarkDeleted"])
    }

    fn decode_field_replication_state<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.replication_state.unmarshal_msg(bytes), &["ReplicationState"])
    }

    fn decode_field_data<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.data, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_bytes_bytes)), &["Data"])
    }

    fn decode_field_num_versions<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.num_versions, msgp::read_int_bytes), &["NumVersions"])
    }

    fn decode_field_successor_mod_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.successor_mod_time, msgp::read_wire_time_bytes), &["SuccessorModTime"])
    }

    fn decode_field_fresh<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.fresh, msgp::read_bool_bytes), &["Fresh"])
    }

    fn decode_field_idx<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.idx, msgp::read_int_bytes), &["Idx"])
    }

    fn decode_field_checksum<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.checksum, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_bytes_bytes)), &["Checksum"])
    }

    fn decode_field_versioned<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.versioned, msgp::read_bool_bytes), &["Versioned"])
    }
}
