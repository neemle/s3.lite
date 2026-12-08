//! Hand written decode-only helper that reads just the data dir of a version (the codec of xlMetaDataDirDecoder is hand written,
//! too).
use crate::cmd::xl_storage_format_v2::{XlMetaDataDirDecoder, XlMetaDataDirDecoderObjectV2};
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

// A shallow decoder: reads the data dir of the version object and skips everything else.
impl XlMetaDataDirDecoder {
    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (rest, seen) = msgp::read_map_fields_masked(self, bytes, DATA_DIR_DECODER_FIELDS)?;
        msgp::clear_unless_seen(seen, 0x1, &mut self.object_v2);
        Ok(rest)
    }

    fn decode_object_v2<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let read_object = msgp::read_option_into(bytes, &mut self.object_v2, |bytes, object| msgp::read_map_fields(object, bytes, DATA_DIR_OBJECT_FIELDS));
        msgp::wrap(read_object, &["ObjectV2"])
    }
}

impl XlMetaDataDirDecoderObjectV2 {
    fn decode_data_dir<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_exact_bytes(bytes, &mut self.data_dir[..]), &["ObjectV2", "DataDir"])
    }
}

const DATA_DIR_DECODER_FIELDS: &[msgp::FieldDecoder<XlMetaDataDirDecoder>] = &[msgp::FieldDecoder { name: "V2Obj", bit: 0x1, decode: XlMetaDataDirDecoder::decode_object_v2 }];

const DATA_DIR_OBJECT_FIELDS: &[msgp::FieldDecoder<XlMetaDataDirDecoderObjectV2>] = &[msgp::FieldDecoder { name: "DDir", bit: 0, decode: XlMetaDataDirDecoderObjectV2::decode_data_dir }];
