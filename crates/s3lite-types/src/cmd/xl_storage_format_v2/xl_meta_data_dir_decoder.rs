use crate::cmd::xl_storage_format_v2::XlMetaDataDirDecoderObjectV2;

/// xlMetaDataDirDecoder is a shallow decoder for decoding object datadir only.
#[derive(Clone, Debug, Default)]
pub(crate) struct XlMetaDataDirDecoder {
    pub object_v2: Option<XlMetaDataDirDecoderObjectV2>,
}
