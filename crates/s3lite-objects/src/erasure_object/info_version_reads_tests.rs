//! What a metadata read answers when nothing is there, and what a per-disk rename refuses to write.
use crate::erasure_object::info_version::rename_on_disk;
use crate::erasure_object::{has_version, join_errs, missing_version_error, pick_latest_quorum_files_info};
use crate::object_version_revision_tests::object_info;
use crate::prelude::*;
use crate::restore_generation_tests::drive::MetadataDrive;
use crate::*;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_v1_meta::drive_format;
use std::sync::Arc;

fn staged_rename() -> RenameMove {
    RenameMove { src: StoragePath::new(SysDirs::standard().tmp(), "staged-object"), dst: StoragePath::new("reports", "report.csv") }
}

#[test]
fn a_read_that_found_nothing_names_the_version_it_asked_for() {
    assert!(s3lite_errkit::has(&missing_version_error(""), &StorageError::FileNotFound), "an unversioned read reports the object itself as absent");
    assert!(s3lite_errkit::has(&missing_version_error("the-version"), &StorageError::FileVersionNotFound), "a read for a version reports only that version as absent");
}

#[test]
fn a_metadata_that_is_not_a_valid_object_marks_every_drive_corrupt() {
    let mut broken = object_info();
    broken.erasure.index = 0; // no drive of the set holds shard number zero
    let mut metadata = XlMetaV2::default();
    metadata.add_version(broken).unwrap();
    let bytes = metadata.append_to(Vec::new()).unwrap();

    let raw = vec![RawFileInfo { buf: Some(bytes.clone()) }, RawFileInfo { buf: Some(bytes) }];
    let mut errs = vec![None, None];

    let file_infos = pick_latest_quorum_files_info(&raw, &mut errs, ObjectRef::new("reports", "report.csv"), false, false);

    assert!(file_infos.iter().all(|info| info.version_id.is_empty()), "no drive hands out a version of an object that is not valid");
    assert!(errs.iter().all(|error| error.as_ref().is_some_and(|error| s3lite_errkit::has(&error, &StorageError::FileCorrupt))), "every drive that answered is marked corrupt: {}", join_errs(&errs));
}

#[tokio::test]
async fn a_rename_gives_the_drive_the_shard_index_of_its_place_in_the_set() {
    let drive = Arc::new(MetadataDrive::new(Err(StorageError::FileNotFound)));
    let mut staged = object_info();
    staged.set_inline_data();
    staged.erasure.index = 0; // the writer has not placed the shard yet

    let (signature, old_data_dir) = rename_on_disk(Some(drive.clone()), staged_rename(), staged, 2).await.unwrap();

    assert!(signature.is_empty() && old_data_dir.is_empty(), "an inline rename returns no version signature and no previous data dir");
    let renamed = drive.renamed_infos();
    let [written] = renamed.as_slice() else { panic!("the drive received exactly one object") };
    assert_eq!(written.erasure.index, 3, "the drive at position two of the set stores shard three");
}

#[tokio::test]
async fn a_rename_refuses_a_shard_index_outside_the_set() {
    let drive = Arc::new(MetadataDrive::new(Err(StorageError::FileNotFound)));
    let mut staged = object_info();
    staged.set_inline_data();
    staged.erasure.index = 9; // a set of four drives has no ninth shard

    let error = rename_on_disk(Some(drive.clone()), staged_rename(), staged, 2).await.err().unwrap();

    assert!(s3lite_errkit::has(&error, &StorageError::FileCorrupt), "{error:#}");
    assert!(drive.renamed_infos().is_empty(), "an invalid object is never written to the drive");
}

#[tokio::test]
async fn a_rename_for_a_disk_that_is_gone_reports_the_disk() {
    let error = rename_on_disk(None, staged_rename(), object_info(), 0).await.err().unwrap();

    assert!(s3lite_errkit::has(&error, &StorageError::DiskNotFound), "{error:#}");
}

#[test]
fn a_drive_whose_only_version_is_the_free_version_of_a_transition_holds_nothing_a_read_can_return() {
    let mut tiered = object_info();
    tiered.transition_status = crate::internal::bucket::lifecycle::TRANSITION_COMPLETE.into();
    tiered.set_tier_free_version_id(&uuid::Uuid::new_v4().to_string());
    let mut metadata = XlMetaV2::default();
    metadata.add_version(tiered.clone()).unwrap();
    metadata.add_free_version(tiered).unwrap();
    let record = metadata.append_to(Vec::new()).unwrap();
    let retired: Vec<_> = drive_format(XlMetaSettings::default()).decode(&record).unwrap().versions.into_iter().filter(|version| version.flags.free_version).collect();
    assert_eq!(retired.len(), 1, "the completed transition recorded exactly one free-version");
    let retired_only = retired.as_slice();

    assert!(!has_version(Some(retired_only), false), "a free-version left by a transition is not a version a read can return, so the drive counts as unanswered");
    assert!(has_version(Some(retired_only), true), "a caller that asks for free versions sees it, which is what schedules its cleanup");
    assert!(!has_version(None, true), "a drive with no metadata at all holds no version either way");
}

fn drive_record(build: impl FnOnce(&mut XlMetaV2)) -> RawFileInfo {
    let mut metadata = XlMetaV2::default();
    build(&mut metadata);
    RawFileInfo { buf: Some(metadata.append_to(Vec::new()).unwrap()) }
}

fn free_only() -> RawFileInfo {
    drive_record(|metadata| {
        // a transitioned version, whose free version tracks the content on the tier
        let mut tiered = object_info();
        tiered.version_id = "33333333-3333-4333-8333-333333333333".into();
        tiered.transition_status = crate::internal::bucket::lifecycle::TRANSITION_COMPLETE.into();
        metadata.add_version(tiered.clone()).unwrap();
        tiered.set_tier_free_version_id("44444444-4444-4444-8444-444444444444");
        metadata.add_free_version(tiered).unwrap();
        // only the free version stays on the drive
        metadata.versions.retain(|version| version.header.free_version());
        assert_eq!(metadata.versions.len(), 1);
    })
}

#[test]
fn drives_that_hold_only_a_free_version_answer_an_ordinary_read_as_a_missing_name() {
    let raw = vec![free_only(), free_only(), free_only()];
    let mut errs = vec![None, None, None];

    let file_infos = pick_latest_quorum_files_info(&raw, &mut errs, ObjectRef::new("reports", "report.csv"), false, false);

    assert!(file_infos.iter().all(|info| info.version_id.is_empty()));
    assert!(errs.iter().all(|error| error.as_ref().is_some_and(|error| s3lite_errkit::has(error, &StorageError::FileNotFound))), "{}", join_errs(&errs));
}

#[test]
fn drives_that_hold_only_a_free_version_hand_it_to_a_read_that_asks_for_free_versions() {
    let raw = vec![free_only(), free_only(), free_only()];
    let mut errs = vec![None, None, None];

    let file_infos = pick_latest_quorum_files_info(&raw, &mut errs, ObjectRef::new("reports", "report.csv"), false, true);

    assert!(errs.iter().all(Option::is_none), "{}", join_errs(&errs));
    assert!(file_infos.iter().all(|info| info.tier_free_version()));
}

#[test]
fn a_version_of_an_unknown_type_under_the_null_header_stays_an_error_of_its_drive() {
    let held = |type_byte: u8| {
        let mut record = drive_record(|metadata| metadata.add_version(object_info()).unwrap());
        // the same version, as a drive that holds an entry the server cannot read
        let marker = XlMetaV2Version { type_: VersionType(type_byte), ..Default::default() };
        let mut metadata = XlMetaV2::default();
        metadata.versions.push(XlMetaV2ShallowVersion {
            header: XlMetaV2VersionHeader { type_: VersionType(type_byte), ..Default::default() },
            meta: marker.marshal_msg(Vec::new()).unwrap(),
        });
        record.buf = Some(metadata.append_to(Vec::new()).unwrap());
        record
    };
    let raw = vec![held(4), held(4), held(4)];
    let mut errs = vec![None, None, None];

    let file_infos = pick_latest_quorum_files_info(&raw, &mut errs, ObjectRef::new("reports", "report.csv"), false, false);

    assert!(file_infos.iter().all(|info| info.version_id.is_empty()), "no drive hands out a version nobody can read");
    assert!(errs.iter().all(Option::is_some), "every drive keeps its error: {}", join_errs(&errs));
}

#[test]
fn a_record_whose_metadata_checksum_does_not_match_stays_a_corrupt_file_of_its_drive() {
    let healthy = drive_record(|metadata| metadata.add_version(object_info()).unwrap());
    let mut damaged = healthy.clone();
    let bytes = damaged.buf.as_mut().unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0xff;
    let raw = vec![healthy.clone(), healthy, damaged];
    let mut errs = vec![None, None, None];

    pick_latest_quorum_files_info(&raw, &mut errs, ObjectRef::new("reports", "report.csv"), false, false);

    assert!(errs[2].as_ref().is_some_and(|error| s3lite_errkit::has(error, &StorageError::FileCorrupt)), "{}", join_errs(&errs));
}
