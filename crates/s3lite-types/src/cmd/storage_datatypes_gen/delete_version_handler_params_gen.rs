//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/storage-datatypes_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::storage_datatypes::{DeleteVersionHandlerParams, DeleteVersionsErrsResp, DiskInfo};
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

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
