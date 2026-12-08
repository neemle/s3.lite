//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/storage-datatypes_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::storage_datatypes::{
    RenameFileHandlerParams, RenameOptions, RenamePartHandlerParams,
    UpdateMetadataOpts, VolInfo, VolsInfo,
};
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

impl RenameFileHandlerParams {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 5);
        output = msgp::append_string(output, "id");
        output = msgp::append_string(output, &self.disk_id);
        output = msgp::append_string(output, "sv");
        output = msgp::append_string(output, &self.src_volume);
        output = msgp::append_string(output, "sp");
        output = msgp::append_string(output, &self.src_file_path);
        output = msgp::append_string(output, "dv");
        output = msgp::append_string(output, &self.dst_volume);
        output = msgp::append_string(output, "dp");
        output = msgp::append_string(output, &self.dst_file_path);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, RENAME_FILE_HANDLER_PARAMS_FIELDS)
    }

    fn decode_field_disk_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.disk_id, msgp::read_string_bytes), &["DiskID"])
    }

    fn decode_field_src_volume<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.src_volume, msgp::read_string_bytes), &["SrcVolume"])
    }

    fn decode_field_src_file_path<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.src_file_path, msgp::read_string_bytes), &["SrcFilePath"])
    }

    fn decode_field_dst_volume<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.dst_volume, msgp::read_string_bytes), &["DstVolume"])
    }

    fn decode_field_dst_file_path<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.dst_file_path, msgp::read_string_bytes), &["DstFilePath"])
    }
}

const RENAME_FILE_HANDLER_PARAMS_FIELDS: &[msgp::FieldDecoder<RenameFileHandlerParams>] = &[
    msgp::FieldDecoder { name: "id", bit: 0, decode: RenameFileHandlerParams::decode_field_disk_id },
    msgp::FieldDecoder { name: "sv", bit: 0, decode: RenameFileHandlerParams::decode_field_src_volume },
    msgp::FieldDecoder { name: "sp", bit: 0, decode: RenameFileHandlerParams::decode_field_src_file_path },
    msgp::FieldDecoder { name: "dv", bit: 0, decode: RenameFileHandlerParams::decode_field_dst_volume },
    msgp::FieldDecoder { name: "dp", bit: 0, decode: RenameFileHandlerParams::decode_field_dst_file_path },
];

impl RenameOptions {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 1);
        output = msgp::append_string(output, "BaseOptions");
        output = self.base_options.encode_msg(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, RENAME_OPTIONS_FIELDS)
    }

    fn decode_field_base_options<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.base_options.unmarshal_msg(bytes), &["BaseOptions"])
    }
}

const RENAME_OPTIONS_FIELDS: &[msgp::FieldDecoder<RenameOptions>] = &[
    msgp::FieldDecoder { name: "BaseOptions", bit: 0, decode: RenameOptions::decode_field_base_options },
];

impl RenamePartHandlerParams {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 7);
        output = msgp::append_string(output, "id");
        output = msgp::append_string(output, &self.disk_id);
        output = msgp::append_string(output, "sv");
        output = msgp::append_string(output, &self.src_volume);
        output = msgp::append_string(output, "sp");
        output = msgp::append_string(output, &self.src_file_path);
        output = msgp::append_string(output, "dv");
        output = msgp::append_string(output, &self.dst_volume);
        output = msgp::append_string(output, "dp");
        output = msgp::append_string(output, &self.dst_file_path);
        output = msgp::append_string(output, "m");
        output = msgp::append_bytes(output, &self.meta[..]);
        output = msgp::append_string(output, "kp");
        output = msgp::append_string(output, &self.skip_parent);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, RENAME_PART_HANDLER_PARAMS_FIELDS)
    }

    fn decode_field_disk_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.disk_id, msgp::read_string_bytes), &["DiskID"])
    }

    fn decode_field_src_volume<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.src_volume, msgp::read_string_bytes), &["SrcVolume"])
    }

    fn decode_field_src_file_path<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.src_file_path, msgp::read_string_bytes), &["SrcFilePath"])
    }

    fn decode_field_dst_volume<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.dst_volume, msgp::read_string_bytes), &["DstVolume"])
    }

    fn decode_field_dst_file_path<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.dst_file_path, msgp::read_string_bytes), &["DstFilePath"])
    }

    fn decode_field_meta<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.meta, msgp::read_bytes_bytes), &["Meta"])
    }

    fn decode_field_skip_parent<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.skip_parent, msgp::read_string_bytes), &["SkipParent"])
    }
}

const RENAME_PART_HANDLER_PARAMS_FIELDS: &[msgp::FieldDecoder<RenamePartHandlerParams>] = &[
    msgp::FieldDecoder { name: "id", bit: 0, decode: RenamePartHandlerParams::decode_field_disk_id },
    msgp::FieldDecoder { name: "sv", bit: 0, decode: RenamePartHandlerParams::decode_field_src_volume },
    msgp::FieldDecoder { name: "sp", bit: 0, decode: RenamePartHandlerParams::decode_field_src_file_path },
    msgp::FieldDecoder { name: "dv", bit: 0, decode: RenamePartHandlerParams::decode_field_dst_volume },
    msgp::FieldDecoder { name: "dp", bit: 0, decode: RenamePartHandlerParams::decode_field_dst_file_path },
    msgp::FieldDecoder { name: "m", bit: 0, decode: RenamePartHandlerParams::decode_field_meta },
    msgp::FieldDecoder { name: "kp", bit: 0, decode: RenamePartHandlerParams::decode_field_skip_parent },
];

impl UpdateMetadataOpts {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 1);
        output = msgp::append_string(output, "np");
        output = msgp::append_bool(output, self.no_persistence);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, UPDATE_METADATA_OPTS_FIELDS)
    }

    fn decode_field_no_persistence<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.no_persistence, msgp::read_bool_bytes), &["NoPersistence"])
    }
}

const UPDATE_METADATA_OPTS_FIELDS: &[msgp::FieldDecoder<UpdateMetadataOpts>] = &[
    msgp::FieldDecoder { name: "np", bit: 0, decode: UpdateMetadataOpts::decode_field_no_persistence },
];

impl VolInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_array_header(bytes, 3);
        output = msgp::append_string(output, &self.name);
        output = msgp::append_wire_time(output, self.created.clone());
        output = msgp::append_wire_time(output, self.deleted.clone());
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut bytes = msgp::read_tuple_header(bytes, 3)?;
        bytes = self.decode_field_name(bytes)?;
        bytes = self.decode_field_created(bytes)?;
        bytes = self.decode_field_deleted(bytes)?;
        Ok(bytes)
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
}


pub fn vols_info_marshal_msg(value: &VolsInfo, bytes: Vec<u8>) -> Result<Vec<u8>> {
    let output = bytes;
    Ok(msgp::append_array_with(output, value.iter(), |output, item| item.encode_msg(output)))
}

pub fn vols_info_unmarshal_msg<'a>(value: &mut VolsInfo, bytes: &'a [u8]) -> Result<&'a [u8]> {
    msgp::wrap(msgp::read_array_into(bytes, value, |bytes, slot| slot.unmarshal_msg(bytes)), &["VolsInfo"])
}
