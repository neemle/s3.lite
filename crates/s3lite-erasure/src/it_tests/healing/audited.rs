use s3lite_types::cmd::FileInfo;
use std::collections::HashMap;
use crate::it_tests::healing::disks::Disks;

pub(super) struct Audited {
    pub(super) by_disk: HashMap<usize, Vec<i32>>,
    pub(super) by_part: HashMap<usize, Vec<i32>>,
    pub(super) online: Disks,
    pub(super) metas: Vec<FileInfo>,
}
