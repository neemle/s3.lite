//! What the cross-review of the commit found: a commit changes one place at a time and can put every one back, and a crash
//! at any call leaves an object that reads.

use super::fakes::{data_dir_name, moved_version, object, version};
use super::records::{id, mark, old_form, remove};
use super::review::{commit, next_null, staging};
use super::support::{Rig, at, live};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{DataDirId, DataDirectory, Deletion, DriveError, Location, UploadCommit, Version};

const LEGACY: &[u8] = b"{\"legacy\"}";

fn data(byte: u8) -> String {
    format!("bucket/k/{}", data_dir_name(byte))
}

#[test]
fn a_heal_that_fails_leaves_the_data_that_is_live() {
    for kind in [std::io::ErrorKind::Other, std::io::ErrorKind::NotFound, std::io::ErrorKind::PermissionDenied] {
        for calls in 0.. {
            let rig = Rig::new();
            commit(&rig, "k", version(0, 10), false, &live()).unwrap();
            *rig.files.kind.lock().unwrap() = kind;
            rig.fuse.arm(calls);
            let _ = commit(&rig, "k", version(0, 10), true, &live());
            let blew = rig.fuse.blew();
            rig.fuse.arm(-1);
            assert!(rig.exists(&format!("{}/part.1", data(100))), "{kind:?} {calls}");
            if !blew {
                break;
            }
        }
    }
}

#[test]
fn a_heal_keeps_what_it_replaces_until_the_record_is_published() {
    let rig = Rig::new();
    commit(&rig, "k", version(0, 10), false, &live()).unwrap();
    rig.put(&format!("{}/part.1", data(100)), b"damaged");
    rig.forget_log();
    commit(&rig, "k", version(0, 10), true, &live()).unwrap();
    assert_eq!(std::fs::read(rig.path(&format!("{}/part.1", data(100)))).unwrap(), b"shard");
    let calls = rig.logged();
    let swap = calls.iter().position(|call| call.starts_with("rename ") && call.contains(&data_dir_name(100))).unwrap();
    let record = calls.iter().position(|call| call.starts_with("rename ") && call.ends_with("k/xl.meta")).unwrap();
    assert!(swap < record);
    assert!(!calls.iter().any(|call| call.starts_with("remove_tree") && call.contains(&data_dir_name(100))));
}

#[test]
fn a_heal_of_a_current_version_keeps_the_converted_data_a_version_still_names() {
    let rig = Rig::new();
    rig.write("k", old_form(0, b"legacy"));
    rig.write("k", version(1, 20));
    rig.put("bucket/k/legacy/part.1", b"old");
    commit(&rig, "k", version(1, 20), true, &live()).unwrap();
    assert_eq!(std::fs::read(rig.path("bucket/k/legacy/part.1")).unwrap(), b"old");
}

#[test]
fn a_heal_that_leaves_no_version_naming_the_converted_data_puts_it_aside() {
    let rig = Rig::new();
    rig.write("k", old_form(0, b"legacy"));
    rig.put("bucket/k/legacy/part.1", b"old");
    commit(&rig, "k", version(0, 20), true, &live()).unwrap();
    assert!(!rig.exists("bucket/k/legacy"));
}

fn parts_of_the_first_servers(rig: &Rig) {
    rig.put("bucket/k/xl.json", LEGACY);
    rig.put("bucket/k/part.1", b"one");
    rig.put("bucket/k/part.2", b"two");
}

/// The record of the object points at parts that are there.
pub(super) fn reads(rig: &Rig) {
    let text = ["xl.meta", "xl.json"].iter().filter_map(|name| std::fs::read(rig.path(&format!("bucket/k/{name}"))).ok()).next();
    let text = text.expect("a record");
    let place = if text.starts_with(b"{") { "bucket/k/part" } else { "bucket/k/legacy/part" };
    for number in [1, 2] {
        assert!(rig.exists(&format!("{place}.{number}")), "{place}.{number}");
    }
}

#[test]
fn a_crash_at_any_call_of_a_conversion_leaves_an_object_that_reads_and_the_next_commit_finishes() {
    for calls in 0.. {
        let rig = Rig::first();
        parts_of_the_first_servers(&rig);
        rig.fuse.crash(calls);
        let _ = commit(&rig, "k", version(1, 20), false, &live());
        let blew = rig.fuse.blew();
        rig.fuse.arm(-1);
        reads(&rig);
        commit(&rig, "k", version(1, 20), false, &live()).or_else(|_| commit(&rig, "k", version(2, 30), false, &live())).unwrap();
        reads(&rig);
        assert!(rig.exists("bucket/k/legacy/part.1"));
        if !blew {
            break;
        }
    }
}

#[test]
fn the_undo_of_an_overwrite_of_a_converted_object_brings_the_parts_back() {
    let rig = Rig::first();
    parts_of_the_first_servers(&rig);
    let replaced = commit(&rig, "k", version(0, 20), false, &live()).unwrap();
    assert_eq!(replaced, Some(DataDirectory::Named(b"legacy".to_vec())));
    assert!(!rig.exists("bucket/k/part.1"));
    let undo = Deletion::Remove {
        id: id(0),
        restore: replaced,
        free_version: None,
    };
    rig.drive.delete_version(at("k"), undo, &live()).unwrap();
    assert_eq!(std::fs::read(rig.path("bucket/k/xl.meta")).unwrap(), LEGACY);
    assert_eq!(std::fs::read(rig.path("bucket/k/part.1")).unwrap(), b"one");
    assert_eq!(std::fs::read(rig.path("bucket/k/part.2")).unwrap(), b"two");
    assert!(!rig.exists("bucket/k/legacy"));
}

#[test]
fn the_undo_restores_the_saved_record_exactly_when_the_commit_left_a_free_version() {
    let rig = Rig::new();
    commit(&rig, "k", moved_version(0, 10), false, &live()).unwrap();
    let before = rig.drive.read_record(at("k"), true).unwrap();
    let replaced = commit(&rig, "k", next_null(), false, &live()).unwrap();
    assert!(replaced.is_some());
    assert_ne!(rig.drive.read_record(at("k"), true).unwrap(), before);
    let undo = Deletion::Remove {
        id: id(0),
        restore: replaced,
        free_version: None,
    };
    rig.drive.delete_version(at("k"), undo, &live()).unwrap();
    assert_eq!(rig.drive.read_record(at("k"), true).unwrap(), before);
    assert!(!rig.exists(&data(7)));
}

#[test]
fn an_undo_that_names_a_record_that_is_not_kept_fails_and_changes_nothing() {
    let rig = Rig::new();
    commit(&rig, "k", version(0, 10), false, &live()).unwrap();
    let before = rig.drive.read_record(at("k"), true).unwrap();
    let undo = Deletion::Remove {
        id: id(0),
        restore: Some(DataDirectory::Id(DataDirId([9; 16]))),
        free_version: None,
    };
    assert!(rig.drive.delete_version(at("k"), undo, &live()).is_err());
    assert_eq!(rig.drive.read_record(at("k"), true).unwrap(), before);
}

#[test]
fn a_marker_added_to_an_object_whose_record_is_text_keeps_the_object() {
    let rig = Rig::new();
    rig.put("bucket/k/xl.meta", LEGACY);
    rig.put("bucket/k/part.1", b"old");
    rig.drive.delete_version(at("k"), mark(1, false), &live()).unwrap();
    let old = rig.drive.read_version(at("k"), Some(id(0)), false).unwrap();
    assert!(matches!(old.version, Version::Legacy(_)));
    let latest = rig.drive.read_version(at("k"), None, false).unwrap();
    assert!(matches!(latest.version, Version::DeleteMarker(_)));
    assert_eq!(latest.versions, 2);
    assert!(rig.exists("bucket/k/part.1"));
}

#[test]
fn a_marker_added_to_a_file_of_the_oldest_form_keeps_the_object_too() {
    let rig = Rig::first();
    rig.put("bucket/k/xl.json", LEGACY);
    rig.put("bucket/k/part.1", b"old");
    rig.drive.delete_version(at("k"), mark(1, true), &live()).unwrap();
    let old = rig.drive.read_version(at("k"), Some(id(0)), false).unwrap();
    assert!(matches!(old.version, Version::Legacy(_)));
    assert_eq!(rig.drive.read_version(at("k"), None, false).unwrap().versions, 2);
    let request = s3lite_stored_model::ObjectDeletions {
        path: "k".to_string(),
        deletions: vec![mark(2, true)],
    };
    assert_eq!(rig.drive.delete_versions("bucket", vec![request], &live()), [Ok(())]);
    assert_eq!(rig.drive.read_version(at("k"), None, false).unwrap().versions, 3);
}

pub(super) fn sharing(rig: &Rig) {
    let mut reader = object(1, 10, 10);
    reader.data_dir = DataDirId([2; 16]);
    rig.write("k", Version::Object(Box::new(reader)));
    rig.write_inline("k", version(2, 20), Some(b"x"));
}

#[test]
fn a_shard_another_version_reads_survives_the_removal_of_its_owner() {
    let rig = Rig::new();
    sharing(&rig);
    rig.drive.delete_version(at("k"), remove(2), &live()).unwrap();
    let read = rig.drive.read_version(at("k"), Some(id(1)), true).unwrap();
    assert_eq!(read.data.as_deref(), Some(&b"x"[..]));
}

#[test]
fn a_write_may_not_replace_a_shard_another_version_reads() {
    let rig = Rig::new();
    sharing(&rig);
    let write = s3lite_stored_model::NewVersion {
        version: version(2, 30),
        inline: Some(b"y".to_vec()),
        first: false,
    };
    assert!(rig.drive.write_version(at("k"), write, &live()).is_err());
    let read = rig.drive.read_version(at("k"), Some(id(1)), true).unwrap();
    assert_eq!(read.data.as_deref(), Some(&b"x"[..]));
}

#[test]
fn a_commit_that_the_codec_refuses_changes_nothing() {
    let rig = Rig::new();
    sharing(&rig);
    let volume = staging();
    rig.put(&format!("{volume}/u/{}/part.1", data_dir_name(102)), b"new");
    let request = UploadCommit {
        staged: Location::new(&volume, "u"),
        object: at("k"),
        version: version(2, 40),
        inline: None,
        healing: false,
        free_version: None,
    };
    let answer = rig.drive.commit_upload(request, &live());
    assert_eq!(answer, Err(DriveError::InvalidArgument));
    assert!(rig.exists(&format!("{volume}/u/{}/part.1", data_dir_name(102))));
}
