//! What a review of the drive found: data that could be lost, and objects of the oldest form.

use super::failures::sweep;
use super::fakes::{SYSTEM, data_dir_name, object, version};
use super::records::{id, remove};
use super::support::{Rig, abandoned, at, formats, live, settings};
use crate::{DriveSettings, V1Drive};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{
    DataDirectory, Deletion, DriveError, Location, NewVersion, ObjectDeletions, Removing, UploadCommit, Version,
    VersionId, WalkRequest,
};

const LEGACY: &[u8] = b"{\"legacy\"}";

fn staging() -> String {
    format!("{SYSTEM}/tmp")
}

fn trash() -> String {
    format!("{SYSTEM}/tmp/.trash")
}

fn commit(rig: &Rig, key: &str, version: Version, healing: bool, cancel: &std::sync::atomic::AtomicBool) -> Result<Option<DataDirectory>, DriveError> {
    if let Some(DataDirectory::Id(data)) = version.data_dir() {
        rig.put(&format!("{}/u/{}/part.1", staging(), data_dir_name(data.0[0])), b"shard");
    }
    let volume = staging();
    let request = UploadCommit {
        staged: Location::new(&volume, "u"),
        object: at(key),
        version,
        inline: None,
        healing,
        free_version: None,
    };
    rig.drive.commit_upload(request, cancel)
}

fn drop_trash(rig: &Rig) {
    std::fs::remove_dir_all(rig.path(&trash())).unwrap();
}

#[test]
fn a_tree_is_removed_when_the_trash_directory_is_missing() {
    for immediate in [false, true] {
        let rig = Rig::new();
        rig.put("bucket/d/f", b"x");
        drop_trash(&rig);
        let how = Removing {
            recursive: true,
            immediate,
        };
        rig.drive.delete_path(at("d"), how).unwrap();
        assert!(!rig.exists("bucket/d"));
        assert_eq!(rig.entries(&trash()), usize::from(!immediate));
    }
}

#[test]
fn the_data_of_a_version_is_removed_when_the_trash_directory_is_missing() {
    let rig = Rig::new();
    rig.write("k", version(1, 10));
    let data = format!("bucket/k/{}", data_dir_name(101));
    rig.put(&format!("{data}/part.1"), b"x");
    drop_trash(&rig);
    rig.drive.delete_version(at("k"), remove(1), &live()).unwrap();
    assert!(!rig.exists("bucket/k"));
}

#[test]
fn a_path_that_is_gone_is_not_an_error_with_or_without_a_trash_directory() {
    let rig = Rig::new();
    drop_trash(&rig);
    let how = Removing {
        recursive: true,
        immediate: false,
    };
    assert_eq!(rig.drive.delete_path(at("nothing"), how), Ok(()));
    assert!(!rig.exists(&trash()));
}

#[test]
fn a_cancelled_heal_leaves_the_data_that_is_there() {
    let rig = Rig::new();
    commit(&rig, "k", version(0, 10), false, &live()).unwrap();
    let held = format!("bucket/k/{}/part.1", data_dir_name(100));
    let record = std::fs::read(rig.path("bucket/k/xl.meta")).unwrap();
    let healed = commit(&rig, "k", version(0, 10), true, &abandoned());
    assert_eq!(healed, Err(DriveError::Canceled));
    assert_eq!(std::fs::read(rig.path(&held)).unwrap(), b"shard");
    assert_eq!(std::fs::read(rig.path("bucket/k/xl.meta")).unwrap(), record);
}

#[test]
fn a_record_that_cannot_be_read_is_refused_by_a_commit_and_dropped_by_a_heal() {
    let rig = Rig::new();
    rig.put("bucket/k/xl.meta", b"garbage");
    let refused = commit(&rig, "k", version(0, 10), false, &live());
    assert_eq!(refused, Err(DriveError::FileCorrupt));
    assert_eq!(std::fs::read(rig.path("bucket/k/xl.meta")).unwrap(), b"garbage");
    assert_eq!(commit(&rig, "k", version(0, 10), true, &live()), Ok(None));
    assert!(rig.drive.read_version(at("k"), None, false).is_ok());
}

#[test]
fn an_overwrite_of_a_converted_version_is_taken_back() {
    let rig = Rig::new();
    rig.put("bucket/k/xl.meta", LEGACY);
    rig.put("bucket/k/legacy/part.1", b"old");
    let replaced = commit(&rig, "k", version(0, 20), false, &live()).unwrap();
    let legacy = DataDirectory::Named(b"legacy".to_vec());
    assert_eq!(replaced, Some(legacy.clone()));
    assert_eq!(std::fs::read(rig.path("bucket/k/legacy/xl.meta.bkp")).unwrap(), LEGACY);
    let undo = Deletion::Remove {
        id: id(0),
        restore: replaced,
        free_version: None,
    };
    rig.drive.delete_version(at("k"), undo, &live()).unwrap();
    assert_eq!(std::fs::read(rig.path("bucket/k/xl.meta")).unwrap(), LEGACY);
    assert_eq!(std::fs::read(rig.path("bucket/k/legacy/part.1")).unwrap(), b"old");
    assert!(rig.drive.read_version(at("k"), None, false).is_ok());
}

#[test]
fn a_restore_names_a_directory_that_has_a_name() {
    let rig = Rig::new();
    rig.write("k", version(0, 10));
    let undo = Deletion::Remove {
        id: id(0),
        restore: Some(DataDirectory::Named(b"../x".to_vec())),
        free_version: None,
    };
    assert_eq!(rig.drive.delete_version(at("k"), undo, &live()), Err(DriveError::InvalidArgument));
}

#[test]
fn a_text_record_is_read_as_the_version_it_holds() {
    let rig = Rig::new();
    rig.put("bucket/k/xl.meta", LEGACY);
    let read = rig.drive.read_version(at("k"), None, false).unwrap();
    assert!(matches!(read.version, Version::Legacy(_)));
    let record = rig.drive.read_record(at("k"), true).unwrap();
    assert!(record.starts_with(b"XL"));
    rig.put("bucket/broken/xl.meta", b"{broken");
    let broken = rig.drive.read_version(at("broken"), None, false);
    assert_eq!(broken.map(|_| ()), Err(DriveError::FileCorrupt));
}

#[test]
fn a_file_of_the_oldest_form_is_read_only_on_a_drive_of_the_first_layout() {
    let first = Rig::first();
    first.put("bucket/k/xl.json", LEGACY);
    let read = first.drive.read_version(at("k"), None, false).unwrap();
    assert!(matches!(read.version, Version::Legacy(_)));
    assert!(first.drive.read_record(at("k"), false).unwrap().starts_with(b"XL"));
    let other = Rig::new();
    other.put("bucket/k/xl.json", LEGACY);
    assert_eq!(other.drive.read_version(at("k"), None, false).map(|_| ()), Err(DriveError::FileNotFound));
    assert_eq!(other.drive.read_record(at("k"), false), Err(DriveError::FileNotFound));
}

fn listed(rig: &Rig) -> Vec<(String, bool)> {
    let request = WalkRequest {
        volume: "bucket".to_string(),
        base: String::new(),
        recursive: true,
        filter_prefix: String::new(),
        forward_to: String::new(),
        limit: 0,
        report_not_found: false,
    };
    let mut names = Vec::new();
    rig.drive
        .walk(&request, &mut |entry| {
            names.push((entry.name, entry.record.starts_with(b"XL")));
            Ok(())
        })
        .unwrap();
    names
}

#[test]
fn a_walk_lists_the_files_of_the_oldest_form_only_on_a_drive_of_the_first_layout() {
    let first = Rig::first();
    first.put("bucket/a/xl.json", LEGACY);
    first.put("bucket/b/c/xl.json", LEGACY);
    first.put("bucket/d/xl.meta", LEGACY);
    first.put("bucket/e/xl.json", b"{broken");
    let found = listed(&first);
    let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["a", "b/", "b/c", "d", "e"]);
    let current: Vec<bool> = found.iter().map(|(_, current)| *current).collect();
    assert_eq!(current, [true, false, true, true, false]);
    let other = Rig::new();
    other.put("bucket/a/xl.json", LEGACY);
    assert_eq!(listed(&other), []);
}

#[test]
fn a_file_of_the_oldest_form_goes_with_its_directory() {
    let rig = Rig::first();
    rig.put("bucket/k/xl.json", LEGACY);
    rig.put("bucket/k/part.1", b"old");
    rig.drive.delete_version(at("k"), remove(1), &live()).unwrap();
    assert!(!rig.exists("bucket/k"));
    rig.put("bucket/m/xl.json", LEGACY);
    let request = ObjectDeletions {
        path: "m".to_string(),
        deletions: vec![remove(1)],
    };
    assert_eq!(rig.drive.delete_versions("bucket", vec![request], &live()), [Ok(())]);
    assert!(!rig.exists("bucket/m"));
    rig.put("bucket/n/xl.json", LEGACY);
    let marker = super::records::mark(1, false);
    assert_eq!(rig.drive.delete_version(at("n"), marker, &live()), Ok(()));
    assert!(!rig.exists("bucket/n"));
}

#[test]
fn a_file_of_the_oldest_form_is_replaced_updated_and_cleaned_as_a_text_record_is() {
    let rig = Rig::first();
    rig.put("bucket/k/xl.json", LEGACY);
    assert_eq!(rig.drive.update_version(at("k"), version(1, 10), true, &live()), Err(DriveError::VersionNotFound));
    assert_eq!(rig.drive.remove_unreferenced(at("k"), &live()), Ok(()));
    assert!(rig.exists("bucket/k/xl.json"));
    let write = NewVersion {
        version: version(1, 10),
        inline: None,
        first: false,
    };
    rig.drive.write_version(at("k"), write, &live()).unwrap();
    assert!(rig.drive.read_version(at("k"), Some(id(1)), false).is_ok());
}

#[test]
fn a_commit_over_a_file_of_the_oldest_form_keeps_it_as_a_legacy_version() {
    let rig = Rig::first();
    rig.put("bucket/k/xl.json", LEGACY);
    rig.put("bucket/k/part.1", b"old");
    let replaced = commit(&rig, "k", version(1, 20), false, &live());
    assert_eq!(replaced, Ok(None));
    assert!(!rig.exists("bucket/k/xl.json"));
    assert_eq!(std::fs::read(rig.path("bucket/k/legacy/part.1")).unwrap(), b"old");
    let old = rig.drive.read_version(at("k"), Some(VersionId([0; 16])), false).unwrap();
    assert!(matches!(old.version, Version::Legacy(_)));
    assert_eq!(rig.drive.read_version(at("k"), None, false).unwrap().versions, 2);
}

#[test]
fn a_commit_over_parts_of_the_first_servers_moves_them_into_the_converted_directory() {
    let rig = Rig::first();
    rig.put("bucket/k/part.1", b"one");
    rig.put("bucket/k/part.2", b"two");
    commit(&rig, "k", version(1, 20), false, &live()).unwrap();
    assert_eq!(std::fs::read(rig.path("bucket/k/legacy/part.1")).unwrap(), b"one");
    assert_eq!(std::fs::read(rig.path("bucket/k/legacy/part.2")).unwrap(), b"two");
    assert!(!rig.exists("bucket/k/part.1"));
}

#[test]
fn a_commit_that_fails_puts_the_parts_back() {
    let rig = Rig::first();
    rig.put("bucket/k/part.1", b"one");
    let volume = staging();
    let request = UploadCommit {
        staged: Location::new(&volume, "missing"),
        object: at("k"),
        version: version(1, 20),
        inline: None,
        healing: false,
        free_version: None,
    };
    assert!(rig.drive.commit_upload(request, &live()).is_err());
    assert_eq!(std::fs::read(rig.path("bucket/k/part.1")).unwrap(), b"one");
    assert!(!rig.exists("bucket/k/legacy"));
}

#[test]
fn a_directory_without_parts_gets_no_converted_directory() {
    let rig = Rig::first();
    rig.put("bucket/k/other", b"x");
    commit(&rig, "k", version(1, 20), false, &live()).unwrap();
    assert!(!rig.exists("bucket/k/legacy"));
    assert!(rig.exists("bucket/k/other"));
}

fn parts_of_the_first_servers(rig: &Rig) {
    rig.put("bucket/k/xl.json", LEGACY);
    rig.put("bucket/k/part.1", b"one");
    rig.put("bucket/k/part.2", b"two");
}

fn commit_over_them(rig: &Rig) {
    let _ = commit(rig, "k", version(1, 20), false, &live());
}

/// Whatever fails, a part is where it was or in the converted directory, and the record of the object is kept.
fn parts_are_somewhere(rig: &Rig) {
    for part in ["part.1", "part.2"] {
        let here = rig.exists(&format!("bucket/k/{part}"));
        let moved = rig.exists(&format!("bucket/k/legacy/{part}"));
        assert!(here != moved, "{part}");
    }
    assert!(rig.exists("bucket/k/xl.json") || rig.exists("bucket/k/xl.meta"));
}

#[test]
fn no_failure_of_a_commit_over_the_oldest_form_loses_a_part() {
    sweep(
        |rig| {
            let first = Rig::first();
            std::fs::copy(first.path(&format!("{SYSTEM}/format.json")), rig.path(&format!("{SYSTEM}/format.json"))).unwrap();
            parts_of_the_first_servers(rig);
        },
        commit_over_them,
        parts_are_somewhere,
    );
}

#[test]
fn a_global_sync_follows_the_rename_of_the_file_of_the_oldest_form() {
    let rig = Rig::first();
    let synced = DriveSettings {
        global_sync: true,
        ..settings(rig.path(""))
    };
    let drive = V1Drive::open_on(rig.files.clone(), synced, formats(&rig.fuse)).unwrap();
    rig.put("bucket/k/xl.json", LEGACY);
    rig.forget_log();
    let volume = staging();
    rig.put(&format!("{volume}/u/{}/part.1", data_dir_name(101)), b"shard");
    let request = UploadCommit {
        staged: Location::new(&volume, "u"),
        object: at("k"),
        version: version(1, 20),
        inline: None,
        healing: false,
        free_version: None,
    };
    drive.commit_upload(request, &live()).unwrap();
    let calls = rig.logged();
    let adopted = calls.iter().position(|call| call.starts_with("rename ") && call.ends_with("k/xl.meta")).unwrap();
    assert_eq!(calls[adopted + 1], "sync_file_systems");
}

#[test]
fn a_drive_without_a_format_record_holds_no_object_of_the_oldest_form() {
    let rig = Rig::first();
    rig.put("bucket/k/xl.json", LEGACY);
    std::fs::remove_file(rig.path(&format!("{SYSTEM}/format.json"))).unwrap();
    let read = rig.drive.read_record(at("k"), false);
    assert!(read.is_err());
}

#[test]
fn a_count_of_shards_that_no_set_can_have_is_a_damaged_record() {
    let rig = Rig::new();
    let mut huge = object(1, 10, 10);
    huge.erasure.data_shards = 300;
    assert_eq!(rig.drive.check_parts(at("k"), &huge, None), Err(DriveError::FileCorrupt));
    huge.erasure.data_shards = 2;
    huge.erasure.parity_shards = 300;
    assert_eq!(rig.drive.check_parts(at("k"), &huge, None), Err(DriveError::FileCorrupt));
}
