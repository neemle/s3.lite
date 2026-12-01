//! Which drives of a read count as unreachable when an object is checked for dangling:
//! the drive that answered DiskNotFound, and the part check that found no drive at all.
use crate::cmd::StorageError;
use crate::erasure_object::dangling_evidence::DanglingEvidence;
use crate::prelude::*;
use crate::*;

#[test]
fn a_drive_that_answered_disk_not_found_is_the_only_offline_one() {
    let errs: Vec<Option<Error>> = vec![Some(anyhow::Error::new(StorageError::DiskNotFound)), None, Some(anyhow::Error::new(StorageError::FileNotFound))];
    let meta: Vec<FileInfo> = Vec::new();
    let evidence = DanglingEvidence { meta_arr: &meta, errs: &errs, data_errs_by_part: None };

    assert_eq!(evidence.offline_disks(), 1, "a missing file is not an offline drive");
}

#[test]
fn a_part_check_that_found_no_drive_marks_that_drive_offline() {
    let errs: Vec<Option<Error>> = vec![None, None];
    let meta: Vec<FileInfo> = Vec::new();
    let parts: HashMap<i32, Vec<i32>> = HashMap::from([(0, vec![CHECK_PART_SUCCESS, CHECK_PART_DISK_NOT_FOUND])]);
    let evidence = DanglingEvidence { meta_arr: &meta, errs: &errs, data_errs_by_part: Some(&parts) };

    assert_eq!(evidence.offline_disks(), 1, "the drive that missed every part of the scan is gone");
}
