use crate::it_tests::common::*;
use crate::it_tests::healing::constants::{BUCKET, DATA_DIR, OBJECT};
use crate::it_tests::healing::disks::Disks;

/// An object of `SIZE` bytes erasure coded onto six drives (shard files under the data dir) with its xl.meta on each.
pub(super) struct Stored {
    pub(super) drives: Vec<Drive>,
    pub(super) disks: Disks,
}

impl Stored {
pub(super) fn part_path(&self, drive: usize) -> std::path::PathBuf {
        self.drives[drive].path(&format!("{BUCKET}/{OBJECT}/{DATA_DIR}/part.1"))
    }
}
