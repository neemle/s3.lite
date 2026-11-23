use crate::cmd::xl_storage_format_v2::XlMetaV2VersionHeader;

#[derive(Clone, Debug, Default)]
pub struct XlMetaV2ShallowVersion {
    pub header: XlMetaV2VersionHeader,
    pub meta: Vec<u8>,
}
