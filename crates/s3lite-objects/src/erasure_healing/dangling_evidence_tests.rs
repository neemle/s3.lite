//! When the answers of the drives let a heal purge an object whose parts it can no longer read.
use super::dangling_evidence::DanglingEvidence;
use crate::internal::bucket::lifecycle;
use crate::prelude::*;
use crate::*;

/// One row per part of the object: what each drive answered for that part.
fn part_rows(rows: &[&[i32]]) -> HashMap<usize, Vec<i32>> {
    rows.iter().enumerate().map(|(part, codes)| (part, codes.to_vec())).collect()
}

fn answers(kinds: &[Option<StorageError>]) -> Vec<Option<Error>> {
    kinds.iter().map(|kind| kind.clone().map(anyhow::Error::new)).collect()
}

fn stored(name: &str) -> FileInfo {
    let mut info = new_file_info(name, 2, 2);
    info.erasure.index = 1;
    info
}

#[test]
fn the_part_row_with_the_most_absences_is_the_one_that_counts() {
    let rows = part_rows(&[
        &[CHECK_PART_FILE_NOT_FOUND, CHECK_PART_FILE_NOT_FOUND, CHECK_PART_SUCCESS],
        &[CHECK_PART_FILE_NOT_FOUND, CHECK_PART_SUCCESS, CHECK_PART_SUCCESS],
    ]);
    let evidence = DanglingEvidence::gather(&[], &answers(&[None, None, None]), &rows);

    assert_eq!(evidence.not_found_parts_errs, 2, "the worst part row speaks for the object");
    assert_eq!(evidence.non_actionable_parts_errs, 0);
}

#[test]
fn a_part_row_that_also_holds_a_reason_no_heal_can_act_on_keeps_the_object() {
    let info = stored("report.csv");
    let rows = part_rows(&[&[CHECK_PART_FILE_NOT_FOUND, CHECK_PART_DISK_NOT_FOUND]]);
    let evidence = DanglingEvidence::gather(&[info.clone()], &answers(&[None, None]), &rows);

    assert_eq!(evidence.non_actionable_parts_errs, 1, "an unreadable drive is not a missing part");
    assert!(
        !evidence.is_dangling(&info),
        "the object is not purged while a drive may still be repaired"
    );
}

#[test]
fn an_object_no_drive_can_read_is_purged_only_when_most_of_its_parts_are_gone() {
    let unreadable = FileInfo::default();
    let rows = part_rows(&[&[CHECK_PART_FILE_NOT_FOUND, CHECK_PART_FILE_NOT_FOUND, CHECK_PART_FILE_NOT_FOUND]]);

    let two_drives = DanglingEvidence::gather(&[unreadable.clone(), unreadable.clone()], &answers(&[]), &rows);
    assert!(two_drives.is_dangling(&unreadable), "three parts gone on a two-drive set: nothing to recover");

    let seven_drives = DanglingEvidence::gather(&vec![unreadable.clone(); 7], &answers(&[]), &rows);
    assert!(
        !seven_drives.is_dangling(&unreadable),
        "three parts of a seven-drive set may still be rebuilt"
    );
}

#[test]
fn a_delete_marker_is_gone_when_most_drives_lost_it() {
    let mut marker = stored("report.csv");
    marker.deleted = true;

    let lost = DanglingEvidence::gather(&[marker.clone()], &answers(&[Some(StorageError::FileNotFound); 4]), &HashMap::new());
    assert!(lost.is_dangling(&marker), "four of four drives answer an absence");

    let held = DanglingEvidence::gather(&[marker.clone()], &answers(&[Some(StorageError::FileNotFound), Some(StorageError::FileNotFound), None, None]), &HashMap::new());
    assert!(!held.is_dangling(&marker), "half the drives still hold the marker");
}

#[test]
fn the_parts_of_a_tiered_version_are_not_expected_on_these_drives() {
    let mut tiered = stored("report.csv");
    tiered.transition_status = lifecycle::TRANSITION_COMPLETE.into();

    let rows = part_rows(&[&[CHECK_PART_FILE_NOT_FOUND, CHECK_PART_FILE_NOT_FOUND, CHECK_PART_FILE_NOT_FOUND]]);
    let evidence = DanglingEvidence::gather(&[tiered.clone()], &answers(&[Some(StorageError::FileNotFound), None, None, None]), &rows);

    assert!(
        !evidence.is_dangling(&tiered),
        "the contents live on the tier, so their absence here proves nothing"
    );
}