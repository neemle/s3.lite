//! Which data comes with a version, what a part record answers, and renaming a part.

use super::fakes::{SYSTEM, TRANSITION, data_dir_name, object, version};
use super::records::{data, data_dir};
use super::support::{Rig, at, live};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{DriveError, Location, ObjectVersion, UploadCommit, Version};
use std::io::ErrorKind;

fn held(rig: &Rig, key: &str, version: ObjectVersion) -> Option<Vec<u8>> {
    let id = version.id.0[0];
    rig.write_inline(key, Version::Object(Box::new(version)), Some(b"inline"));
    data_dir(rig, key, id);
    data(rig, key)
}

#[test]
fn the_null_version_and_an_empty_object_keep_their_inline_data() {
    let rig = Rig::new();
    assert_eq!(held(&rig, "null", object(0, 10, 10)).as_deref(), Some(&b"inline"[..]));
    assert_eq!(held(&rig, "empty", object(1, 10, 0)).as_deref(), Some(&b"inline"[..]));
}

#[test]
fn a_part_that_wins_but_is_not_read_along_brings_nothing() {
    let rig = Rig::new();
    let mut two = object(1, 10, 10);
    two.parts.numbers = vec![1, 2];
    assert_eq!(held(&rig, "two", two), None);
    assert_eq!(held(&rig, "large", object(1, 10, 1 << 20)), None);
}

fn moved(marked: bool, restored: bool) -> ObjectVersion {
    let mut moved = object(1, 10, 10);
    let mut system = vec![(TRANSITION.to_vec(), b"complete".to_vec())];
    if marked {
        system.push((b"x-test-internal-inline-data".to_vec(), b"true".to_vec()));
    }
    moved.system = Some(system);
    if restored {
        moved.user = Some(vec![(b"x-amz-restore".to_vec(), b"v".to_vec())]);
    }
    moved
}

#[test]
fn inline_data_of_a_moved_version_counts_only_with_a_restored_copy() {
    let rig = Rig::new();
    assert_eq!(held(&rig, "away", moved(true, false)), None);
    assert_eq!(held(&rig, "back", moved(true, true)).as_deref(), Some(&b"inline"[..]));
}

#[test]
fn a_part_without_its_record_is_a_missing_file() {
    let rig = Rig::new();
    rig.put("bucket/u/part.1", b"data");
    let records = rig.drive.read_part_records("bucket", &["u/part.1.meta"]).unwrap();
    assert_eq!(records, [Err(DriveError::FileNotFound)]);
}

#[test]
fn a_part_that_cannot_be_reached_or_placed_is_named() {
    let rig = Rig::new();
    rig.put("bucket/s/p", b"part");
    rig.put("bucket/file", b"x");
    rig.put("bucket/u/part.1/inside", b"x");
    let below = rig.drive.rename_part(at("s/p"), at("file/part.1"), b"m");
    assert_eq!(below, Err(DriveError::FileAccessDenied));
    let onto = rig.drive.rename_part(at("s/p"), at("u/part.1"), b"m");
    assert_eq!(onto, Err(DriveError::FileAccessDenied));
    *rig.files.kind.lock().unwrap() = ErrorKind::PermissionDenied;
    let mut unknown = 0;
    for calls in 0..30 {
        rig.forget_log();
        rig.fuse.arm(calls);
        let answer = rig.drive.rename_part(at("s/p"), at("v/part.1"), b"m");
        unknown += u32::from(answer == Err(DriveError::UploadNotFound));
        rig.fuse.arm(-1);
        rig.put("bucket/s/p", b"part");
    }
    assert_eq!(unknown, 2);
}

#[test]
fn a_finished_upload_goes_to_the_trash_with_its_empty_parent() {
    let rig = Rig::new();
    let uploads = format!("{SYSTEM}/multipart");
    rig.put(&format!("{uploads}/h/u/{}/part.1", data_dir_name(101)), b"new");
    rig.put(&format!("{uploads}/h/u/left"), b"x");
    let request = UploadCommit {
        staged: Location::new(&uploads, "h/u"),
        object: at("k"),
        version: version(1, 10),
        inline: None,
        healing: false,
        free_version: None,
    };
    rig.drive.commit_upload(request, &live()).unwrap();
    assert!(!rig.exists(&format!("{uploads}/h")));
    assert!(rig.exists(&uploads));
    assert_eq!(rig.entries(&format!("{SYSTEM}/tmp/.trash")), 1);
}

#[test]
fn a_version_without_parts_or_with_a_foreign_key_is_read() {
    let rig = Rig::new();
    let mut none = object(1, 10, 10);
    none.parts.numbers = Vec::new();
    assert_eq!(held(&rig, "none", none).as_deref(), Some(&b"inline"[..]));
    let mut foreign = object(1, 10, 10);
    foreign.system = Some(vec![(vec![0xff], b"v".to_vec())]);
    assert_eq!(held(&rig, "foreign", foreign).as_deref(), Some(&b"12345"[..]));
}
