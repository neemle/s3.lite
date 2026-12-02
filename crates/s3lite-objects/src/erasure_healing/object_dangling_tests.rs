//! What one drive answers about itself, and when a directory or an object counts as dangling.
use super::heal_meta_error::HealMetaError;
use super::object_dangling::*;
use crate::admin_types;
use crate::*;
use anyhow::Error;
use crate::internal::bucket::lifecycle;
use crate::prelude::Arc;
use crate::restore_generation_tests::drive::MetadataDrive;
use s3lite_ctx::Ctx;

fn answer(kind: StorageError) -> Option<Error> {
    Some(kind.into())
}

#[test]
fn a_drive_answer_becomes_the_state_the_admin_reports() {
    assert_eq!(object_err_to_drive_state(None), admin_types::DRIVE_STATE_OK);
    let offline: Error = StorageError::DiskNotFound.into();
    assert_eq!(object_err_to_drive_state(Some(&offline)), admin_types::DRIVE_STATE_OFFLINE);

    for kind in [StorageError::FileNotFound, StorageError::FileVersionNotFound, StorageError::VolumeNotFound] {
        let reason: Error = kind.into();
        assert_eq!(object_err_to_drive_state(Some(&reason)), admin_types::DRIVE_STATE_MISSING, "{reason}");
    }
    for reason in [HealMetaError::PartMissing, HealMetaError::OutdatedXLMeta, HealMetaError::LegacyXLMeta] {
        let reason: Error = reason.into();
        assert_eq!(object_err_to_drive_state(Some(&reason)), admin_types::DRIVE_STATE_MISSING, "{reason}");
    }
    let corrupt: Error = StorageError::FileCorrupt.into();
    assert_eq!(object_err_to_drive_state(Some(&corrupt)), admin_types::DRIVE_STATE_CORRUPT);
    let part_corrupt: Error = HealMetaError::PartCorrupt.into();
    assert_eq!(object_err_to_drive_state(Some(&part_corrupt)), admin_types::DRIVE_STATE_CORRUPT);

    let unreadable: Error = InsufficientReadQuorum::default().into();
    assert_eq!(object_err_to_drive_state(Some(&unreadable)), format!("{} ({})", admin_types::DRIVE_STATE_UNKNOWN, unreadable));
}

#[test]
fn a_bucket_is_absent_from_every_drive_only_when_all_of_them_say_so() {
    assert!(is_all_volume_not_found(&vec![answer(StorageError::VolumeNotFound), answer(StorageError::VolumeNotFound)]));
    assert!(!is_all_volume_not_found(&vec![answer(StorageError::VolumeNotFound), answer(StorageError::DiskNotFound)]), "one drive did not answer with an absence");
    assert!(!is_all_volume_not_found(&vec![answer(StorageError::VolumeNotFound), None]), "one drive holds the bucket");
}

#[test]
fn a_directory_is_all_not_found_only_when_every_drive_answered_with_an_absence() {
    assert!(!is_all_not_found(&[]), "no drive answered at all");

    let answers = || -> Vec<Option<Error>> {
        [StorageError::FileNotFound, StorageError::VolumeNotFound, StorageError::FileVersionNotFound]
            .map(|kind| Some::<Error>(kind.into())).into_iter().collect()
    };
    assert!(is_all_not_found(&answers()));

    let mut silent = answers();
    silent[1] = None;
    assert!(!is_all_not_found(&silent), "a drive that answered without an error holds the directory");

    let mut faulty = answers();
    faulty[2] = answer(StorageError::DiskNotFound);
    assert!(!is_all_not_found(&faulty), "an unreadable drive may hold the directory");
}

#[test]
fn a_directory_is_dangling_only_when_most_drives_hold_nothing_and_one_holds_something() {
    let absent = || answer(StorageError::FileNotFound);
    assert!(is_object_dir_dangling(&vec![None, absent(), absent(), answer(StorageError::VolumeNotFound)]), "one drive holds it, three do not");
    assert!(is_object_dir_dangling(&vec![answer(StorageError::VolumeNotEmpty), absent(), absent(), absent()]), "a non-empty directory counts as held");
    assert!(is_object_dir_dangling(&vec![answer(StorageError::DiskNotFound), absent(), absent(), absent()]), "an unreadable drive counts as held");
    assert!(!is_object_dir_dangling(&vec![absent(), absent(), absent()]), "nothing holds it: it was simply deleted");
    assert!(!is_object_dir_dangling(&vec![None, None, answer(StorageError::VolumeNotFound)]), "most drives hold it: it is not dangling");
}

#[test]
fn part_results_split_into_missing_parts_and_reasons_no_heal_can_act_on() {
    assert_eq!(dangling_part_errs_count(&[CHECK_PART_SUCCESS, CHECK_PART_SUCCESS]), (0, 0));
    assert_eq!(dangling_part_errs_count(&[CHECK_PART_FILE_NOT_FOUND, CHECK_PART_FILE_NOT_FOUND]), (2, 0));
    assert_eq!(dangling_part_errs_count(&[CHECK_PART_SUCCESS, CHECK_PART_FILE_NOT_FOUND, CHECK_PART_DISK_NOT_FOUND]), (1, 1));
}

#[test]
fn metadata_absences_are_healable_while_every_other_reason_is_not() {
    assert_eq!(dangling_meta_errs_count(&[]), (0, 0));
    let errs: Vec<Option<Error>> = [StorageError::FileNotFound, StorageError::FileVersionNotFound]
        .map(|kind| Some::<Error>(kind.into())).into_iter().collect();
    assert_eq!(dangling_meta_errs_count(&errs), (2, 0));
    let mut mixed = errs;
    mixed[0] = answer(StorageError::DiskNotFound);
    assert_eq!(dangling_meta_errs_count(&mixed), (1, 1));
}

#[test]
fn an_answer_of_a_drive_is_compared_by_identity_not_by_message() {
    assert!(error_equals(&answer(StorageError::FileNotFound), &StorageError::FileNotFound));
    assert!(!error_equals(&answer(StorageError::FileNotFound), &StorageError::VolumeNotFound));
    assert!(!error_equals(&None, &StorageError::FileNotFound));
}

#[test]
fn a_delete_marker_has_no_parts_to_heal_on_a_drive() {
    let mut marker = new_file_info("report.csv", 2, 2);
    marker.erasure.index = 1;
    marker.deleted = true;

    let (heal_meta, heal_data, reason) = should_heal_object_on_disk(None, &[CHECK_PART_FILE_NOT_FOUND], &marker, &marker);
    assert!(
        !heal_meta && !heal_data && reason.is_none(),
        "a delete marker writes no part.N files: {reason:?}"
    );
}

#[test]
fn the_parts_of_a_version_that_moved_to_a_tier_are_not_checked_on_the_drive() {
    let mut tiered = new_file_info("report.csv", 2, 2);
    tiered.erasure.index = 1;
    tiered.transition_status = lifecycle::TRANSITION_COMPLETE.into();

    let (heal_meta, heal_data, reason) = should_heal_object_on_disk(None, &[CHECK_PART_FILE_NOT_FOUND], &tiered, &tiered);
    assert!(
        !heal_meta && !heal_data && reason.is_none(),
        "the contents are on the tier, so their absence here is not damage: {reason:?}"
    );
}

#[tokio::test]
async fn a_drive_that_still_holds_entries_in_the_directory_refuses_to_call_it_absent() {
    let drive = Arc::new(MetadataDrive::new(Err(StorageError::FileNotFound)));
    drive.list_returns(&["report.csv"]);

    let answers = stat_all_dirs(&Ctx::background(), &[Some(drive.clone())], "reports", "report.csv").await;
    let reason = answers[0].as_ref().expect("the drive answered for its directory");
    assert!(s3lite_errkit::has(reason, &StorageError::VolumeNotEmpty), "{reason:#}");
}
