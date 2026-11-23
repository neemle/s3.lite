use s3lite_api::cmd::*;
use s3lite_types::cmd::*;

pub(super) struct V7Entry<'a> {
    pub(super) size: u64,
    pub(super) objects: u64,
    pub(super) versions: u64,
    pub(super) kids: &'a [&'a str],
    pub(super) compacted: bool,
    pub(super) szs: &'a [u64],
}
