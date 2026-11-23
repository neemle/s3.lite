use crate::prelude::*;
use crate::*;
use crate::prelude::HashMap;

// What proves an object dangling: the metadata and the errors of all disks, and the per part
// check results of a heal scan (absent for a plain read).
#[derive(Clone, Copy)]
pub struct DanglingEvidence<'a> {
    pub meta_arr: &'a Vec<FileInfo>,
    pub errs: &'a Vec<Option<Error>>,
    pub data_errs_by_part: Option<&'a HashMap<i32, Vec<i32>>>,
}

impl DanglingEvidence<'_> {
// Whether the disk at the index was not reachable.
    fn disk_offline(&self, index: usize) -> bool {
        self.errs[index].as_ref().is_some_and(|error| s3lite_errkit::has(error, &StorageError::DiskNotFound))
            || self.data_errs_by_part.is_some_and(|parts| parts.values().any(|codes| codes[index] == CHECK_PART_DISK_NOT_FOUND))
    }

pub(super) fn offline_disks(&self) -> usize {
        (0..self.errs.len()).filter(|&index| self.disk_offline(index)).count()
    }
}
