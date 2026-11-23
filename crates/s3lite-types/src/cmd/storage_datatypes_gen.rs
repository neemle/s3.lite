//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/storage-datatypes_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::storage_datatypes::{
    BaseOptions, CheckPartsHandlerParams, CheckPartsResp, DeleteBulkReq, DeleteFileHandlerParams,
    DeleteOptions, DeleteVersionHandlerParams, DeleteVersionsErrsResp, DiskInfo, DiskInfoOptions,
    DiskMetrics, FileInfo, FileInfoVersions, FilesInfo, ListDirResult, LocalDiskIDs,
    MetadataHandlerParams, RawFileInfo, ReadAllHandlerParams, ReadPartsReq, ReadPartsResp,
    RenameDataHandlerParams, RenameDataInlineHandlerParams, RenameDataResp,
    RenameFileHandlerParams, RenameOptions, RenamePartHandlerParams, UpdateMetadataOpts, VolInfo,
    VolsInfo, WriteAllHandlerParams,
};
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

impl BaseOptions {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        msgp::append_map_header(bytes, 0)
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BASE_OPTIONS_FIELDS)
    }
}

const BASE_OPTIONS_FIELDS: &[msgp::FieldDecoder<BaseOptions>] = &[];

impl CheckPartsHandlerParams {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 4);
        output = msgp::append_string(output, "id");
        output = msgp::append_string(output, &self.disk_id);
        output = msgp::append_string(output, "v");
        output = msgp::append_string(output, &self.volume);
        output = msgp::append_string(output, "fp");
        output = msgp::append_string(output, &self.file_path);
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
        msgp::read_map_fields(self, bytes, CHECK_PARTS_HANDLER_PARAMS_FIELDS)
    }

    fn decode_field_disk_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.disk_id, msgp::read_string_bytes), &["DiskID"])
    }

    fn decode_field_volume<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.volume, msgp::read_string_bytes), &["Volume"])
    }

    fn decode_field_file_path<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.file_path, msgp::read_string_bytes), &["FilePath"])
    }

    fn decode_field_fi<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.fi.unmarshal_msg(bytes), &["FI"])
    }
}

const CHECK_PARTS_HANDLER_PARAMS_FIELDS: &[msgp::FieldDecoder<CheckPartsHandlerParams>] = &[
    msgp::FieldDecoder { name: "id", bit: 0, decode: CheckPartsHandlerParams::decode_field_disk_id },
    msgp::FieldDecoder { name: "v", bit: 0, decode: CheckPartsHandlerParams::decode_field_volume },
    msgp::FieldDecoder { name: "fp", bit: 0, decode: CheckPartsHandlerParams::decode_field_file_path },
    msgp::FieldDecoder { name: "fi", bit: 0, decode: CheckPartsHandlerParams::decode_field_fi },
];

impl CheckPartsResp {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 1);
        output = msgp::append_string(output, "r");
        output = msgp::append_array_with(output, self.results.iter(), |output, item| msgp::append_int(output, *item as i64));
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, CHECK_PARTS_RESP_FIELDS)
    }

    fn decode_field_results<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.results, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_int_bytes)), &["Results"])
    }
}

const CHECK_PARTS_RESP_FIELDS: &[msgp::FieldDecoder<CheckPartsResp>] = &[
    msgp::FieldDecoder { name: "r", bit: 0, decode: CheckPartsResp::decode_field_results },
];

impl DeleteBulkReq {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 1);
        output = msgp::append_string(output, "p");
        output = msgp::append_array_with(output, self.paths.iter(), |output, item| msgp::append_string(output, item));
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, DELETE_BULK_REQ_FIELDS)
    }

    fn decode_field_paths<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.paths, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["Paths"])
    }
}

const DELETE_BULK_REQ_FIELDS: &[msgp::FieldDecoder<DeleteBulkReq>] = &[
    msgp::FieldDecoder { name: "p", bit: 0, decode: DeleteBulkReq::decode_field_paths },
];

impl DeleteFileHandlerParams {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 4);
        output = msgp::append_string(output, "id");
        output = msgp::append_string(output, &self.disk_id);
        output = msgp::append_string(output, "v");
        output = msgp::append_string(output, &self.volume);
        output = msgp::append_string(output, "fp");
        output = msgp::append_string(output, &self.file_path);
        output = msgp::append_string(output, "do");
        output = self.opts.encode_msg(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, DELETE_FILE_HANDLER_PARAMS_FIELDS)
    }

    fn decode_field_disk_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.disk_id, msgp::read_string_bytes), &["DiskID"])
    }

    fn decode_field_volume<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.volume, msgp::read_string_bytes), &["Volume"])
    }

    fn decode_field_file_path<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.file_path, msgp::read_string_bytes), &["FilePath"])
    }

    fn decode_field_opts<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.opts.unmarshal_msg(bytes), &["Opts"])
    }
}

const DELETE_FILE_HANDLER_PARAMS_FIELDS: &[msgp::FieldDecoder<DeleteFileHandlerParams>] = &[
    msgp::FieldDecoder { name: "id", bit: 0, decode: DeleteFileHandlerParams::decode_field_disk_id },
    msgp::FieldDecoder { name: "v", bit: 0, decode: DeleteFileHandlerParams::decode_field_volume },
    msgp::FieldDecoder { name: "fp", bit: 0, decode: DeleteFileHandlerParams::decode_field_file_path },
    msgp::FieldDecoder { name: "do", bit: 0, decode: DeleteFileHandlerParams::decode_field_opts },
];

impl DeleteOptions {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, self.wire_field_count());
        output = msgp::append_string(output, "BaseOptions");
        output = self.base_options.encode_msg(output);
        output = msgp::append_string(output, "r");
        output = msgp::append_bool(output, self.recursive);
        output = msgp::append_string(output, "i");
        output = msgp::append_bool(output, self.immediate);
        output = msgp::append_string(output, "u");
        output = msgp::append_bool(output, self.undo_write);
        if !self.old_data_dir.is_empty() {
            output = msgp::append_string(output, "o");
            output = msgp::append_string(output, &self.old_data_dir);
        }
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    fn wire_field_count(&self) -> u32 {
        let omitted = [self.old_data_dir.is_empty()];
        5 - omitted.iter().filter(|flag| **flag).count() as u32
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (rest, seen) = msgp::read_map_fields_masked(self, bytes, DELETE_OPTIONS_FIELDS)?;
        self.clear_omitted_fields_1(seen);
        Ok(rest)
    }

    fn clear_omitted_fields_1(&mut self, seen: u32) {
        msgp::clear_unless_seen(seen, 0x1, &mut self.old_data_dir);
    }

    fn decode_field_base_options<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.base_options.unmarshal_msg(bytes), &["BaseOptions"])
    }

    fn decode_field_recursive<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.recursive, msgp::read_bool_bytes), &["Recursive"])
    }

    fn decode_field_immediate<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.immediate, msgp::read_bool_bytes), &["Immediate"])
    }

    fn decode_field_undo_write<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.undo_write, msgp::read_bool_bytes), &["UndoWrite"])
    }

    fn decode_field_old_data_dir<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.old_data_dir, msgp::read_string_bytes), &["OldDataDir"])
    }
}

const DELETE_OPTIONS_FIELDS: &[msgp::FieldDecoder<DeleteOptions>] = &[
    msgp::FieldDecoder { name: "BaseOptions", bit: 0, decode: DeleteOptions::decode_field_base_options },
    msgp::FieldDecoder { name: "r", bit: 0, decode: DeleteOptions::decode_field_recursive },
    msgp::FieldDecoder { name: "i", bit: 0, decode: DeleteOptions::decode_field_immediate },
    msgp::FieldDecoder { name: "u", bit: 0, decode: DeleteOptions::decode_field_undo_write },
    msgp::FieldDecoder { name: "o", bit: 0x1, decode: DeleteOptions::decode_field_old_data_dir },
];

impl DeleteVersionHandlerParams {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 6);
        output = msgp::append_string(output, "id");
        output = msgp::append_string(output, &self.disk_id);
        output = msgp::append_string(output, "v");
        output = msgp::append_string(output, &self.volume);
        output = msgp::append_string(output, "fp");
        output = msgp::append_string(output, &self.file_path);
        output = msgp::append_string(output, "fdm");
        output = msgp::append_bool(output, self.force_del_marker);
        output = msgp::append_string(output, "do");
        output = self.opts.encode_msg(output);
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
        msgp::read_map_fields(self, bytes, DELETE_VERSION_HANDLER_PARAMS_FIELDS)
    }

    fn decode_field_disk_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.disk_id, msgp::read_string_bytes), &["DiskID"])
    }

    fn decode_field_volume<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.volume, msgp::read_string_bytes), &["Volume"])
    }

    fn decode_field_file_path<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.file_path, msgp::read_string_bytes), &["FilePath"])
    }

    fn decode_field_force_del_marker<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.force_del_marker, msgp::read_bool_bytes), &["ForceDelMarker"])
    }

    fn decode_field_opts<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.opts.unmarshal_msg(bytes), &["Opts"])
    }

    fn decode_field_fi<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.fi.unmarshal_msg(bytes), &["FI"])
    }
}

const DELETE_VERSION_HANDLER_PARAMS_FIELDS: &[msgp::FieldDecoder<DeleteVersionHandlerParams>] = &[
    msgp::FieldDecoder { name: "id", bit: 0, decode: DeleteVersionHandlerParams::decode_field_disk_id },
    msgp::FieldDecoder { name: "v", bit: 0, decode: DeleteVersionHandlerParams::decode_field_volume },
    msgp::FieldDecoder { name: "fp", bit: 0, decode: DeleteVersionHandlerParams::decode_field_file_path },
    msgp::FieldDecoder { name: "fdm", bit: 0, decode: DeleteVersionHandlerParams::decode_field_force_del_marker },
    msgp::FieldDecoder { name: "do", bit: 0, decode: DeleteVersionHandlerParams::decode_field_opts },
    msgp::FieldDecoder { name: "fi", bit: 0, decode: DeleteVersionHandlerParams::decode_field_fi },
];

impl DeleteVersionsErrsResp {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 1);
        output = msgp::append_string(output, "e");
        output = msgp::append_array_with(output, self.errs.iter(), |output, item| msgp::append_string(output, item));
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, DELETE_VERSIONS_ERRS_RESP_FIELDS)
    }

    fn decode_field_errs<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.errs, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["Errs"])
    }
}

const DELETE_VERSIONS_ERRS_RESP_FIELDS: &[msgp::FieldDecoder<DeleteVersionsErrsResp>] = &[
    msgp::FieldDecoder { name: "e", bit: 0, decode: DeleteVersionsErrsResp::decode_field_errs },
];

impl DiskInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_array_header(bytes, 18);
        output = msgp::append_uint64(output, self.total as u64);
        output = msgp::append_uint64(output, self.free as u64);
        output = msgp::append_uint64(output, self.used as u64);
        output = msgp::append_uint64(output, self.used_inodes as u64);
        output = msgp::append_uint64(output, self.free_inodes as u64);
        output = msgp::append_uint32(output, self.major as u32);
        output = msgp::append_uint32(output, self.minor as u32);
        output = msgp::append_uint64(output, self.nr_requests as u64);
        output = msgp::append_string(output, &self.fs_type);
        output = msgp::append_bool(output, self.root_disk);
        output = msgp::append_bool(output, self.healing);
        output = msgp::append_bool(output, self.scanning);
        output = msgp::append_string(output, &self.endpoint);
        output = msgp::append_string(output, &self.mount_path);
        output = msgp::append_string(output, &self.id);
        output = msgp::append_bool(output, self.rotational);
        output = self.metrics.encode_msg(output);
        output = msgp::append_string(output, &self.error);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut bytes = msgp::read_tuple_header(bytes, 18)?;
        bytes = self.decode_field_total(bytes)?;
        bytes = self.decode_field_free(bytes)?;
        bytes = self.decode_field_used(bytes)?;
        bytes = self.decode_field_used_inodes(bytes)?;
        bytes = self.decode_field_free_inodes(bytes)?;
        bytes = self.decode_field_major(bytes)?;
        bytes = self.decode_field_minor(bytes)?;
        bytes = self.decode_field_nr_requests(bytes)?;
        bytes = self.decode_field_fs_type(bytes)?;
        bytes = self.decode_field_root_disk(bytes)?;
        bytes = self.decode_field_healing(bytes)?;
        bytes = self.decode_field_scanning(bytes)?;
        bytes = self.decode_field_endpoint(bytes)?;
        bytes = self.decode_field_mount_path(bytes)?;
        bytes = self.decode_field_id(bytes)?;
        bytes = self.decode_field_rotational(bytes)?;
        bytes = self.decode_field_metrics(bytes)?;
        bytes = self.decode_field_error(bytes)?;
        Ok(bytes)
    }

    fn decode_field_total<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total, msgp::read_uint64_bytes), &["Total"])
    }

    fn decode_field_free<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.free, msgp::read_uint64_bytes), &["Free"])
    }

    fn decode_field_used<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.used, msgp::read_uint64_bytes), &["Used"])
    }

    fn decode_field_used_inodes<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.used_inodes, msgp::read_uint64_bytes), &["UsedInodes"])
    }

    fn decode_field_free_inodes<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.free_inodes, msgp::read_uint64_bytes), &["FreeInodes"])
    }

    fn decode_field_major<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.major, msgp::read_uint32_bytes), &["Major"])
    }

    fn decode_field_minor<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.minor, msgp::read_uint32_bytes), &["Minor"])
    }

    fn decode_field_nr_requests<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.nr_requests, msgp::read_uint64_bytes), &["NRRequests"])
    }

    fn decode_field_fs_type<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.fs_type, msgp::read_string_bytes), &["FSType"])
    }

    fn decode_field_root_disk<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.root_disk, msgp::read_bool_bytes), &["RootDisk"])
    }

    fn decode_field_healing<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.healing, msgp::read_bool_bytes), &["Healing"])
    }

    fn decode_field_scanning<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.scanning, msgp::read_bool_bytes), &["Scanning"])
    }

    fn decode_field_endpoint<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.endpoint, msgp::read_string_bytes), &["Endpoint"])
    }

    fn decode_field_mount_path<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.mount_path, msgp::read_string_bytes), &["MountPath"])
    }

    fn decode_field_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.id, msgp::read_string_bytes), &["ID"])
    }

    fn decode_field_rotational<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.rotational, msgp::read_bool_bytes), &["Rotational"])
    }

    fn decode_field_metrics<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.metrics.unmarshal_msg(bytes), &["Metrics"])
    }

    fn decode_field_error<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.error, msgp::read_string_bytes), &["Error"])
    }
}


impl DiskInfoOptions {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "id");
        output = msgp::append_string(output, &self.disk_id);
        output = msgp::append_string(output, "m");
        output = msgp::append_bool(output, self.metrics);
        output = msgp::append_string(output, "np");
        output = msgp::append_bool(output, self.no_op);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, DISK_INFO_OPTIONS_FIELDS)
    }

    fn decode_field_disk_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.disk_id, msgp::read_string_bytes), &["DiskID"])
    }

    fn decode_field_metrics<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.metrics, msgp::read_bool_bytes), &["Metrics"])
    }

    fn decode_field_no_op<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.no_op, msgp::read_bool_bytes), &["NoOp"])
    }
}

const DISK_INFO_OPTIONS_FIELDS: &[msgp::FieldDecoder<DiskInfoOptions>] = &[
    msgp::FieldDecoder { name: "id", bit: 0, decode: DiskInfoOptions::decode_field_disk_id },
    msgp::FieldDecoder { name: "m", bit: 0, decode: DiskInfoOptions::decode_field_metrics },
    msgp::FieldDecoder { name: "np", bit: 0, decode: DiskInfoOptions::decode_field_no_op },
];

impl DiskMetrics {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 7);
        output = msgp::append_string(output, "LastMinute");
        output = msgp::append_map_with(output, self.last_minute.iter(), |output, key| msgp::append_string(output, key), |output, value| value.encode_msg(output));
        output = msgp::append_string(output, "APICalls");
        output = msgp::append_map_with(output, self.api_calls.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_uint64(output, *value as u64));
        output = msgp::append_string(output, "TotalWaiting");
        output = msgp::append_uint32(output, self.total_waiting as u32);
        output = msgp::append_string(output, "TotalErrorsAvailability");
        output = msgp::append_uint64(output, self.total_errors_availability as u64);
        output = msgp::append_string(output, "TotalErrorsTimeout");
        output = msgp::append_uint64(output, self.total_errors_timeout as u64);
        output = msgp::append_string(output, "TotalWrites");
        output = msgp::append_uint64(output, self.total_writes as u64);
        output = msgp::append_string(output, "TotalDeletes");
        output = msgp::append_uint64(output, self.total_deletes as u64);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, DISK_METRICS_FIELDS)
    }

    fn decode_field_last_minute<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.last_minute, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| slot.unmarshal_msg(bytes)), &["LastMinute"])
    }

    fn decode_field_api_calls<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.api_calls, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_uint64_bytes)), &["APICalls"])
    }

    fn decode_field_total_waiting<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total_waiting, msgp::read_uint32_bytes), &["TotalWaiting"])
    }

    fn decode_field_total_errors_availability<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total_errors_availability, msgp::read_uint64_bytes), &["TotalErrorsAvailability"])
    }

    fn decode_field_total_errors_timeout<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total_errors_timeout, msgp::read_uint64_bytes), &["TotalErrorsTimeout"])
    }

    fn decode_field_total_writes<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total_writes, msgp::read_uint64_bytes), &["TotalWrites"])
    }

    fn decode_field_total_deletes<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total_deletes, msgp::read_uint64_bytes), &["TotalDeletes"])
    }
}

const DISK_METRICS_FIELDS: &[msgp::FieldDecoder<DiskMetrics>] = &[
    msgp::FieldDecoder { name: "LastMinute", bit: 0, decode: DiskMetrics::decode_field_last_minute },
    msgp::FieldDecoder { name: "APICalls", bit: 0, decode: DiskMetrics::decode_field_api_calls },
    msgp::FieldDecoder { name: "TotalWaiting", bit: 0, decode: DiskMetrics::decode_field_total_waiting },
    msgp::FieldDecoder { name: "TotalErrorsAvailability", bit: 0, decode: DiskMetrics::decode_field_total_errors_availability },
    msgp::FieldDecoder { name: "TotalErrorsTimeout", bit: 0, decode: DiskMetrics::decode_field_total_errors_timeout },
    msgp::FieldDecoder { name: "TotalWrites", bit: 0, decode: DiskMetrics::decode_field_total_writes },
    msgp::FieldDecoder { name: "TotalDeletes", bit: 0, decode: DiskMetrics::decode_field_total_deletes },
];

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
        output = msgp::append_go_time(output, self.mod_time.clone());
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
        output = msgp::append_go_time(output, self.successor_mod_time.clone());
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
        msgp::wrap(msgp::read_value_into(bytes, &mut self.mod_time, msgp::read_go_time_bytes), &["ModTime"])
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
        msgp::wrap(msgp::read_value_into(bytes, &mut self.successor_mod_time, msgp::read_go_time_bytes), &["SuccessorModTime"])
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


impl FileInfoVersions {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_array_header(bytes, 5);
        output = msgp::append_string(output, &self.volume);
        output = msgp::append_string(output, &self.name);
        output = msgp::append_go_time(output, self.latest_mod_time.clone());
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
        msgp::wrap(msgp::read_value_into(bytes, &mut self.latest_mod_time, msgp::read_go_time_bytes), &["LatestModTime"])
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

impl ReadAllHandlerParams {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "id");
        output = msgp::append_string(output, &self.disk_id);
        output = msgp::append_string(output, "v");
        output = msgp::append_string(output, &self.volume);
        output = msgp::append_string(output, "fp");
        output = msgp::append_string(output, &self.file_path);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, READ_ALL_HANDLER_PARAMS_FIELDS)
    }

    fn decode_field_disk_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.disk_id, msgp::read_string_bytes), &["DiskID"])
    }

    fn decode_field_volume<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.volume, msgp::read_string_bytes), &["Volume"])
    }

    fn decode_field_file_path<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.file_path, msgp::read_string_bytes), &["FilePath"])
    }
}

const READ_ALL_HANDLER_PARAMS_FIELDS: &[msgp::FieldDecoder<ReadAllHandlerParams>] = &[
    msgp::FieldDecoder { name: "id", bit: 0, decode: ReadAllHandlerParams::decode_field_disk_id },
    msgp::FieldDecoder { name: "v", bit: 0, decode: ReadAllHandlerParams::decode_field_volume },
    msgp::FieldDecoder { name: "fp", bit: 0, decode: ReadAllHandlerParams::decode_field_file_path },
];

impl ReadPartsReq {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 1);
        output = msgp::append_string(output, "p");
        output = msgp::append_array_with(output, self.paths.iter(), |output, item| msgp::append_string(output, item));
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, READ_PARTS_REQ_FIELDS)
    }

    fn decode_field_paths<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.paths, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["Paths"])
    }
}

const READ_PARTS_REQ_FIELDS: &[msgp::FieldDecoder<ReadPartsReq>] = &[
    msgp::FieldDecoder { name: "p", bit: 0, decode: ReadPartsReq::decode_field_paths },
];

impl ReadPartsResp {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 1);
        output = msgp::append_string(output, "is");
        output = msgp::append_array_with(output, self.infos.iter(), |output, item| msgp::append_option_with(output, item.as_deref(), |output, value| value.encode_msg(output)));
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, READ_PARTS_RESP_FIELDS)
    }

    fn decode_field_infos<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.infos, |bytes, slot| msgp::read_boxed_option_into(bytes, slot, |bytes, slot| slot.unmarshal_msg(bytes))), &["Infos"])
    }
}

const READ_PARTS_RESP_FIELDS: &[msgp::FieldDecoder<ReadPartsResp>] = &[
    msgp::FieldDecoder { name: "is", bit: 0, decode: ReadPartsResp::decode_field_infos },
];

impl RenameDataHandlerParams {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 7);
        output = msgp::append_string(output, "id");
        output = msgp::append_string(output, &self.disk_id);
        output = msgp::append_string(output, "sv");
        output = msgp::append_string(output, &self.src_volume);
        output = msgp::append_string(output, "sp");
        output = msgp::append_string(output, &self.src_path);
        output = msgp::append_string(output, "dv");
        output = msgp::append_string(output, &self.dst_volume);
        output = msgp::append_string(output, "dp");
        output = msgp::append_string(output, &self.dst_path);
        output = msgp::append_string(output, "fi");
        output = self.fi.encode_msg(output);
        output = msgp::append_string(output, "ro");
        output = self.opts.encode_msg(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, RENAME_DATA_HANDLER_PARAMS_FIELDS)
    }

    fn decode_field_disk_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.disk_id, msgp::read_string_bytes), &["DiskID"])
    }

    fn decode_field_src_volume<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.src_volume, msgp::read_string_bytes), &["SrcVolume"])
    }

    fn decode_field_src_path<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.src_path, msgp::read_string_bytes), &["SrcPath"])
    }

    fn decode_field_dst_volume<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.dst_volume, msgp::read_string_bytes), &["DstVolume"])
    }

    fn decode_field_dst_path<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.dst_path, msgp::read_string_bytes), &["DstPath"])
    }

    fn decode_field_fi<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.fi.unmarshal_msg(bytes), &["FI"])
    }

    fn decode_field_opts<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.opts.unmarshal_msg(bytes), &["Opts"])
    }
}

const RENAME_DATA_HANDLER_PARAMS_FIELDS: &[msgp::FieldDecoder<RenameDataHandlerParams>] = &[
    msgp::FieldDecoder { name: "id", bit: 0, decode: RenameDataHandlerParams::decode_field_disk_id },
    msgp::FieldDecoder { name: "sv", bit: 0, decode: RenameDataHandlerParams::decode_field_src_volume },
    msgp::FieldDecoder { name: "sp", bit: 0, decode: RenameDataHandlerParams::decode_field_src_path },
    msgp::FieldDecoder { name: "dv", bit: 0, decode: RenameDataHandlerParams::decode_field_dst_volume },
    msgp::FieldDecoder { name: "dp", bit: 0, decode: RenameDataHandlerParams::decode_field_dst_path },
    msgp::FieldDecoder { name: "fi", bit: 0, decode: RenameDataHandlerParams::decode_field_fi },
    msgp::FieldDecoder { name: "ro", bit: 0, decode: RenameDataHandlerParams::decode_field_opts },
];

impl RenameDataInlineHandlerParams {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 1);
        output = msgp::append_string(output, "p");
        output = self.rename_data_handler_params.encode_msg(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, RENAME_DATA_INLINE_HANDLER_PARAMS_FIELDS)
    }

    fn decode_field_rename_data_handler_params<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.rename_data_handler_params.unmarshal_msg(bytes), &["RenameDataHandlerParams"])
    }
}

const RENAME_DATA_INLINE_HANDLER_PARAMS_FIELDS: &[msgp::FieldDecoder<RenameDataInlineHandlerParams>] = &[
    msgp::FieldDecoder { name: "p", bit: 0, decode: RenameDataInlineHandlerParams::decode_field_rename_data_handler_params },
];

impl RenameDataResp {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 2);
        output = msgp::append_string(output, "s");
        output = msgp::append_bytes(output, &self.sign[..]);
        output = msgp::append_string(output, "od");
        output = msgp::append_string(output, &self.old_data_dir);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, RENAME_DATA_RESP_FIELDS)
    }

    fn decode_field_sign<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.sign, msgp::read_bytes_bytes), &["Sign"])
    }

    fn decode_field_old_data_dir<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.old_data_dir, msgp::read_string_bytes), &["OldDataDir"])
    }
}

const RENAME_DATA_RESP_FIELDS: &[msgp::FieldDecoder<RenameDataResp>] = &[
    msgp::FieldDecoder { name: "s", bit: 0, decode: RenameDataResp::decode_field_sign },
    msgp::FieldDecoder { name: "od", bit: 0, decode: RenameDataResp::decode_field_old_data_dir },
];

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
        output = msgp::append_go_time(output, self.created.clone());
        output = msgp::append_go_time(output, self.deleted.clone());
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
        msgp::wrap(msgp::read_value_into(bytes, &mut self.created, msgp::read_go_time_bytes), &["Created"])
    }

    fn decode_field_deleted<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.deleted, msgp::read_go_time_bytes), &["Deleted"])
    }
}


pub fn vols_info_marshal_msg(value: &VolsInfo, bytes: Vec<u8>) -> Result<Vec<u8>> {
    let output = bytes;
    Ok(msgp::append_array_with(output, value.iter(), |output, item| item.encode_msg(output)))
}

pub fn vols_info_unmarshal_msg<'a>(value: &mut VolsInfo, bytes: &'a [u8]) -> Result<&'a [u8]> {
    msgp::wrap(msgp::read_array_into(bytes, value, |bytes, slot| slot.unmarshal_msg(bytes)), &["VolsInfo"])
}

impl WriteAllHandlerParams {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 4);
        output = msgp::append_string(output, "id");
        output = msgp::append_string(output, &self.disk_id);
        output = msgp::append_string(output, "v");
        output = msgp::append_string(output, &self.volume);
        output = msgp::append_string(output, "fp");
        output = msgp::append_string(output, &self.file_path);
        output = msgp::append_string(output, "b");
        output = msgp::append_bytes(output, &self.buf[..]);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, WRITE_ALL_HANDLER_PARAMS_FIELDS)
    }

    fn decode_field_disk_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.disk_id, msgp::read_string_bytes), &["DiskID"])
    }

    fn decode_field_volume<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.volume, msgp::read_string_bytes), &["Volume"])
    }

    fn decode_field_file_path<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.file_path, msgp::read_string_bytes), &["FilePath"])
    }

    fn decode_field_buf<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.buf, msgp::read_bytes_bytes), &["Buf"])
    }
}

const WRITE_ALL_HANDLER_PARAMS_FIELDS: &[msgp::FieldDecoder<WriteAllHandlerParams>] = &[
    msgp::FieldDecoder { name: "id", bit: 0, decode: WriteAllHandlerParams::decode_field_disk_id },
    msgp::FieldDecoder { name: "v", bit: 0, decode: WriteAllHandlerParams::decode_field_volume },
    msgp::FieldDecoder { name: "fp", bit: 0, decode: WriteAllHandlerParams::decode_field_file_path },
    msgp::FieldDecoder { name: "b", bit: 0, decode: WriteAllHandlerParams::decode_field_buf },
];
