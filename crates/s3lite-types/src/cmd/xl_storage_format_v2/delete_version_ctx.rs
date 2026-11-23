use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::xl_storage_format_v2::XlMetaV2Version;

/// What DeleteVersion has worked out about the delete before it looks at the stored versions.
pub(super) struct DeleteVersionCtx<'f> {
    pub(super) fi: &'f FileInfo,
    /// The id of the version to delete; zero for the null version.
    pub(super) uv: [u8; 16],
    /// The delete marker to add (empty unless fi.Deleted).
    pub(super) ventry: XlMetaV2Version,
    /// Whether a matching version is updated in place (replication state) instead of removed.
    pub(super) update_version: bool,
}
