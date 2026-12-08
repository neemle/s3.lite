//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/storage-datatypes_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::storage_datatypes::{
    FileInfoVersions, FilesInfo, ListDirResult, LocalDiskIDs, MetadataHandlerParams, RawFileInfo,
};
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

impl FileInfoVersions {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_array_header(bytes, 5);
        output = msgp::append_string(output, &self.volume);
        output = msgp::append_string(output, &self.name);
        output = msgp::append_wire_time(output, self.latest_mod_time.clone());
        output = msgp::append_array_with(output, self.versions.iter(), |output, item| item.encode_msg(output));
        output = msgp::append_array_with(output, self.free_versions.iter(), |output, item| item.encode_msg(output));
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut bytes = msgp::read_tuple_header(bytes, 5)?;
        bytes = self.decode_field_volume(bytes)?;
        bytes = self.decode_field_name(bytes)?;
        bytes = self.decode_field_latest_mod_time(bytes)?;
        bytes = self.decode_field_versions(bytes)?;
        bytes = self.decode_field_free_versions(bytes)?;
        Ok(bytes)
    }

    fn decode_field_volume<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.volume, msgp::read_string_bytes), &["Volume"])
    }

    fn decode_field_name<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.name, msgp::read_string_bytes), &["Name"])
    }

    fn decode_field_latest_mod_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.latest_mod_time, msgp::read_wire_time_bytes), &["LatestModTime"])
    }

    fn decode_field_versions<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.versions, |bytes, slot| slot.unmarshal_msg(bytes)), &["Versions"])
    }

    fn decode_field_free_versions<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.free_versions, |bytes, slot| slot.unmarshal_msg(bytes)), &["FreeVersions"])
    }
}


impl FilesInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 2);
        output = msgp::append_string(output, "Files");
        output = msgp::append_array_with(output, self.files.iter(), |output, item| item.encode_msg(output));
        output = msgp::append_string(output, "IsTruncated");
        output = msgp::append_bool(output, self.is_truncated);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, FILES_INFO_FIELDS)
    }

    fn decode_field_files<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.files, |bytes, slot| slot.unmarshal_msg(bytes)), &["Files"])
    }

    fn decode_field_is_truncated<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.is_truncated, msgp::read_bool_bytes), &["IsTruncated"])
    }
}

const FILES_INFO_FIELDS: &[msgp::FieldDecoder<FilesInfo>] = &[
    msgp::FieldDecoder { name: "Files", bit: 0, decode: FilesInfo::decode_field_files },
    msgp::FieldDecoder { name: "IsTruncated", bit: 0, decode: FilesInfo::decode_field_is_truncated },
];

impl ListDirResult {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 1);
        output = msgp::append_string(output, "e");
        output = msgp::append_array_with(output, self.entries.iter(), |output, item| msgp::append_string(output, item));
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, LIST_DIR_RESULT_FIELDS)
    }

    fn decode_field_entries<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.entries, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["Entries"])
    }
}

const LIST_DIR_RESULT_FIELDS: &[msgp::FieldDecoder<ListDirResult>] = &[
    msgp::FieldDecoder { name: "e", bit: 0, decode: ListDirResult::decode_field_entries },
];

impl LocalDiskIDs {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 1);
        output = msgp::append_string(output, "i");
        output = msgp::append_array_with(output, self.i_ds.iter(), |output, item| msgp::append_string(output, item));
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, LOCAL_DISK_I_DS_FIELDS)
    }

    fn decode_field_i_ds<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.i_ds, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["IDs"])
    }
}

const LOCAL_DISK_I_DS_FIELDS: &[msgp::FieldDecoder<LocalDiskIDs>] = &[
    msgp::FieldDecoder { name: "i", bit: 0, decode: LocalDiskIDs::decode_field_i_ds },
];

impl MetadataHandlerParams {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 6);
        output = msgp::append_string(output, "id");
        output = msgp::append_string(output, &self.disk_id);
        output = msgp::append_string(output, "v");
        output = msgp::append_string(output, &self.volume);
        output = msgp::append_string(output, "ov");
        output = msgp::append_string(output, &self.orig_volume);
        output = msgp::append_string(output, "fp");
        output = msgp::append_string(output, &self.file_path);
        output = msgp::append_string(output, "uo");
        output = self.update_opts.encode_msg(output);
        output = msgp::append_string(output, "fi");
        output = self.fi.encode_msg(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, METADATA_HANDLER_PARAMS_FIELDS)
    }

    fn decode_field_disk_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.disk_id, msgp::read_string_bytes), &["DiskID"])
    }

    fn decode_field_volume<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.volume, msgp::read_string_bytes), &["Volume"])
    }

    fn decode_field_orig_volume<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.orig_volume, msgp::read_string_bytes), &["OrigVolume"])
    }

    fn decode_field_file_path<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.file_path, msgp::read_string_bytes), &["FilePath"])
    }

    fn decode_field_update_opts<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.update_opts.unmarshal_msg(bytes), &["UpdateOpts"])
    }

    fn decode_field_fi<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.fi.unmarshal_msg(bytes), &["FI"])
    }
}

const METADATA_HANDLER_PARAMS_FIELDS: &[msgp::FieldDecoder<MetadataHandlerParams>] = &[
    msgp::FieldDecoder { name: "id", bit: 0, decode: MetadataHandlerParams::decode_field_disk_id },
    msgp::FieldDecoder { name: "v", bit: 0, decode: MetadataHandlerParams::decode_field_volume },
    msgp::FieldDecoder { name: "ov", bit: 0, decode: MetadataHandlerParams::decode_field_orig_volume },
    msgp::FieldDecoder { name: "fp", bit: 0, decode: MetadataHandlerParams::decode_field_file_path },
    msgp::FieldDecoder { name: "uo", bit: 0, decode: MetadataHandlerParams::decode_field_update_opts },
    msgp::FieldDecoder { name: "fi", bit: 0, decode: MetadataHandlerParams::decode_field_fi },
];

impl RawFileInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 1);
        output = msgp::append_string(output, "b");
        output = msgp::append_option_or_with(output, self.buf.as_ref(), |output| msgp::append_nil(output), |output, value| msgp::append_bytes(output, &value[..]));
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, RAW_FILE_INFO_FIELDS)
    }

    fn decode_field_buf<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.buf, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_bytes_bytes)), &["Buf"])
    }
}

const RAW_FILE_INFO_FIELDS: &[msgp::FieldDecoder<RawFileInfo>] = &[
    msgp::FieldDecoder { name: "b", bit: 0, decode: RawFileInfo::decode_field_buf },
];
