//! Versions whose data is on a tier: free versions, commits without data, heals, transitions and expiry.

use super::fakes::{SYSTEM, TRANSITION, data_dir_name, marker, moved_version, object, version};
use super::records::{data_dir, id, read, remove};
use super::support::{Rig, at, live};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{
    DataDirId, DataDirectory, Deletion, DriveError, Location, ObjectDeletions, UploadCommit, Version, VersionId,
};

const FREE: VersionId = VersionId([77; 16]);

fn staging() -> String {
    format!("{SYSTEM}/tmp")
}

/// What a commit asks beyond its version.
#[derive(Clone, Copy)]
struct Asked {
    healing: bool,
    free: Option<VersionId>,
}

const PLAIN: Asked = Asked {
    healing: false,
    free: Some(FREE),
};
const HEAL: Asked = Asked {
    healing: true,
    free: Some(FREE),
};

fn commit(rig: &Rig, version: Version, asked: Asked) -> Result<Option<DataDirectory>, DriveError> {
    let volume = staging();
    let request = UploadCommit {
        staged: Location::new(&volume, "u"),
        object: at("k"),
        version,
        inline: None,
        healing: asked.healing,
        free_version: asked.free,
    };
    rig.drive.commit_upload(request, &live())
}

fn stage(rig: &Rig, directory: u8) {
    rig.put(&format!("{}/u/{}/part.1", staging(), data_dir_name(directory)), b"new");
}

fn next_null(byte: u8) -> Version {
    let mut next = object(0, 20, 10);
    next.data_dir = DataDirId([byte; 16]);
    Version::Object(Box::new(next))
}

fn restoring(byte: u8) -> Version {
    let mut back = object(0, 10, 10);
    back.data_dir = DataDirId([byte; 16]);
    back.system = Some(vec![(TRANSITION.to_vec(), b"complete".to_vec())]);
    let state = b"ongoing-request=\"false\", expiry-date=\"Fri, 01 Jan 2100 00:00:00 GMT\"";
    back.user = Some(vec![(b"x-amz-restore".to_vec(), state.to_vec())]);
    Version::Object(Box::new(back))
}

fn freed(rig: &Rig) -> bool {
    read(rig, "k", 77).is_ok()
}

#[test]
fn only_an_overwrite_of_the_null_version_frees_a_remote_object() {
    for (asked, expected) in [(PLAIN, true), (HEAL, false), (Asked { free: None, ..PLAIN }, false)] {
        let rig = Rig::new();
        rig.write("k", moved_version(0, 10));
        stage(&rig, 7);
        commit(&rig, next_null(7), asked).unwrap();
        assert_eq!(freed(&rig), expected);
    }
}

#[test]
fn a_copy_back_a_named_version_and_a_record_write_free_nothing() {
    let rig = Rig::new();
    rig.write("k", moved_version(0, 10));
    stage(&rig, 100);
    commit(&rig, restoring(100), PLAIN).unwrap();
    assert!(!freed(&rig));
    assert!(rig.exists(&format!("bucket/k/{}/part.1", data_dir_name(100))));
    let rig = Rig::new();
    rig.write("k", moved_version(1, 10));
    stage(&rig, 101);
    commit(&rig, version(1, 20), PLAIN).unwrap();
    assert!(!freed(&rig));
    rig.write("k", moved_version(0, 10));
    rig.write("k", next_null(7));
    assert!(!freed(&rig));
}

#[test]
fn a_removal_frees_the_remote_object_under_the_identity_asked_for() {
    let rig = Rig::new();
    rig.write("k", moved_version(1, 10));
    let quiet = Deletion::Remove {
        id: id(1),
        restore: None,
        free_version: None,
    };
    rig.write("k", version(2, 5));
    rig.drive.delete_version(at("k"), quiet, &live()).unwrap();
    assert!(!freed(&rig));
    rig.write("k", moved_version(1, 10));
    rig.drive.delete_version(at("k"), remove(1), &live()).unwrap();
    assert!(freed(&rig));
    let rig = Rig::new();
    rig.write("k", moved_version(0, 10));
    let over = Deletion::Mark {
        marker: marker(0, 20),
        create: false,
        free_version: Some(FREE),
    };
    rig.drive.delete_version(at("k"), over, &live()).unwrap();
    assert!(freed(&rig));
}

#[test]
fn a_commit_without_data_on_this_drive_writes_the_record_only() {
    let mut empty = object(1, 10, 0);
    empty.parts.stored_sizes = vec![0];
    let mut held = object(1, 10, 10);
    held.system = Some(vec![(b"x-test-internal-inline-data".to_vec(), b"true".to_vec())]);
    let versions = [Version::Object(Box::new(empty)), Version::Object(Box::new(held)), moved_version(1, 10)];
    for version in versions {
        let rig = Rig::new();
        assert_eq!(commit(&rig, version, HEAL), Ok(None));
        assert!(read(&rig, "k", 1).is_ok());
    }
}

#[test]
fn only_a_heal_takes_the_place_of_data_that_is_there() {
    let rig = Rig::new();
    rig.write("k", version(1, 10));
    let kept = data_dir(&rig, "k", 1);
    rig.put("bucket/k/legacy/part.1", b"old");
    stage(&rig, 101);
    assert!(commit(&rig, version(1, 10), PLAIN).is_err());
    assert!(rig.exists("bucket/k/legacy"));
    assert_eq!(commit(&rig, version(1, 10), HEAL), Ok(None));
    assert!(!rig.exists("bucket/k/legacy"));
    assert_eq!(std::fs::read(rig.path(&format!("{kept}/part.1"))).unwrap(), b"new");
}

#[test]
fn a_heal_keeps_no_copy_and_names_no_replaced_data() {
    let rig = Rig::new();
    rig.write("k", version(0, 10));
    stage(&rig, 7);
    assert_eq!(commit(&rig, next_null(7), HEAL), Ok(None));
    assert!(!rig.exists(&format!("bucket/k/{}", data_dir_name(100))));
}

fn transition(byte: u8, status: &[u8]) -> Deletion {
    let system = vec![
        (TRANSITION.to_vec(), status.to_vec()),
        (b"x-test-internal-transition-tier".to_vec(), b"COLD".to_vec()),
    ];
    Deletion::Transition { id: id(byte), system }
}

fn marked(byte: u8) -> Version {
    let mut held = object(byte, 10, 10);
    held.system = Some(vec![(b"x-test-internal-inline-data".to_vec(), b"true".to_vec())]);
    Version::Object(Box::new(held))
}

#[test]
fn a_transition_keeps_the_version_and_drops_its_local_data() {
    let rig = Rig::new();
    rig.write_inline("k", marked(1), Some(b"inline"));
    let data = data_dir(&rig, "k", 1);
    rig.drive.delete_version(at("k"), transition(1, b"complete"), &live()).unwrap();
    let Ok(Version::Object(moved)) = read(&rig, "k", 1) else {
        unreachable!();
    };
    let keys: Vec<&[u8]> = moved.system.iter().flatten().map(|(key, _)| key.as_slice()).collect();
    assert_eq!(keys, [TRANSITION, b"x-test-internal-transition-tier"]);
    assert!(!rig.exists(&data));
    rig.doctor("k", |journal| assert!(journal.inline.is_empty()));
    assert_eq!(rig.drive.counters().deletes, 0);
}

#[test]
fn what_cannot_move_is_refused_and_shared_data_stays() {
    let rig = Rig::new();
    rig.write("k", version(1, 10));
    let data = data_dir(&rig, "k", 1);
    let pending = rig.drive.delete_version(at("k"), transition(1, b"pending"), &live());
    assert_eq!(pending, Err(DriveError::InvalidArgument));
    let absent = rig.drive.delete_version(at("k"), transition(2, b"complete"), &live());
    assert_eq!(absent, Err(DriveError::VersionNotFound));
    rig.write("k", Version::DeleteMarker(marker(3, 30)));
    let gone = rig.drive.delete_version(at("k"), transition(3, b"complete"), &live());
    assert_eq!(gone, Err(DriveError::MethodNotAllowed));
    let mut twin = object(2, 20, 10);
    twin.data_dir = DataDirId([101; 16]);
    rig.write("k", Version::Object(Box::new(twin)));
    let request = ObjectDeletions {
        path: "k".to_string(),
        deletions: vec![transition(9, b"complete"), transition(1, b"complete")],
    };
    let answers = rig.drive.delete_versions("bucket", vec![request], &live());
    assert_eq!(answers, [Ok(())]);
    assert!(rig.exists(&data));
}

fn expire(byte: u8) -> Deletion {
    Deletion::ExpireRestored { id: id(byte) }
}

#[test]
fn an_expiry_succeeds_without_change_where_nothing_was_restored() {
    let rig = Rig::new();
    rig.write("k", version(1, 10));
    rig.write("k", Version::DeleteMarker(marker(2, 20)));
    let data = data_dir(&rig, "k", 1);
    let before = rig.drive.read_record(at("k"), true).unwrap();
    for byte in [1, 2] {
        assert_eq!(rig.drive.delete_version(at("k"), expire(byte), &live()), Ok(()));
    }
    assert_eq!(rig.drive.read_record(at("k"), true).unwrap(), before);
    assert!(rig.exists(&data));
    let absent = rig.drive.delete_version(at("n"), expire(1), &live());
    assert_eq!(absent, Err(DriveError::VersionNotFound));
    let unnamed = rig.drive.delete_version(at("n"), expire(0), &live());
    assert_eq!(unnamed, Err(DriveError::FileNotFound));
    let first = Rig::first();
    for (rig, key, file) in [(&first, "old", "xl.json"), (&rig, "json", "xl.meta")] {
        rig.put(&format!("bucket/{key}/{file}"), b"{\"legacy\"}");
        assert_eq!(rig.drive.delete_version(at(key), expire(1), &live()), Ok(()));
        assert!(rig.exists(&format!("bucket/{key}/{file}")));
    }
}

#[test]
fn an_expired_copy_takes_its_inline_data_along() {
    let rig = Rig::new();
    rig.write_inline("k", restoring(101), Some(b"inline"));
    rig.drive.delete_version(at("k"), expire(0), &live()).unwrap();
    rig.doctor("k", |journal| assert!(journal.inline.is_empty()));
}

#[test]
fn a_transition_that_is_refused_fails_the_whole_object() {
    let rig = Rig::new();
    rig.write("k", version(1, 10));
    let request = ObjectDeletions {
        path: "k".to_string(),
        deletions: vec![transition(1, b"pending")],
    };
    let answers = rig.drive.delete_versions("bucket", vec![request], &live());
    assert_eq!(answers, [Err(DriveError::InvalidArgument)]);
}

#[test]
fn only_a_restore_header_that_says_it_ended_marks_a_copy_back() {
    let headers: [(&str, &str, bool); 3] = [
        ("other", "ongoing-request=false", true),
        ("x-amz-restore", "expiry-date=\"never\"", true),
        ("X-Amz-Restore", "ongoing-request=false", false),
    ];
    for (key, value, expected) in headers {
        let rig = Rig::new();
        rig.write("k", moved_version(0, 10));
        stage(&rig, 100);
        let mut next = object(0, 20, 10);
        next.data_dir = DataDirId([100; 16]);
        next.user = Some(vec![(key.as_bytes().to_vec(), value.as_bytes().to_vec())]);
        commit(&rig, Version::Object(Box::new(next)), PLAIN).unwrap();
        assert_eq!(freed(&rig), expected, "{key}: {value}");
    }
}
