//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/storage-datatypes_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::storage_datatypes::{
    BaseOptions, CheckPartsHandlerParams, CheckPartsResp, DeleteBulkReq, DeleteFileHandlerParams,
    DeleteOptions,
};
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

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
