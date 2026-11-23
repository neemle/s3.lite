//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/storage-datatypes_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::storage_datatypes::WriteAllHandlerParams;
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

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
