use s3lite_types::cmd::FileInfo;
use crate::it_tests::healing::disks::Disks;

/// What the audit works on: the drives, the xl.meta each of them answered and the error of that answer.
pub(super) struct Inputs {
    pub(super) online: Disks,
    pub(super) metas: Vec<FileInfo>,
    pub(super) errs: Vec<Option<anyhow::Error>>,
    pub(super) latest: FileInfo,
    pub(super) by_etag: bool,
}
