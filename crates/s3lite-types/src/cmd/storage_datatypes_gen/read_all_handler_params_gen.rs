//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/storage-datatypes_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::storage_datatypes::{
    ReadAllHandlerParams, ReadPartsReq, ReadPartsResp, RenameDataHandlerParams,
    RenameDataInlineHandlerParams, RenameDataResp,
};
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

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
