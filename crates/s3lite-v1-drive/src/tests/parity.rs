//! What the drive keeps, as the drive it replaces does: records, data and staging that must not be lost.

use super::fakes::{SYSTEM, data_dir_name, marker, object, version};
use super::records::{data, data_dir, mark, read};
use super::support::{Rig, at, formats, live, settings};
use crate::{DriveSettings, V1Drive};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{
    DataDirId, DataDirectory, Deletion, DriveError, Location, NewVersion, ObjectVersion, UploadCommit, Version,
    VersionId,
};

fn staging() -> String {
    format!("{SYSTEM}/tmp")
}

fn next_null() -> Version {
    let mut next = object(0, 40, 10);
    next.data_dir = DataDirId([7; 16]);
    Version::Object(Box::new(next))
}

fn commit_from(
    rig: &Rig,
    volume: &str,
    staged: &str,
    version: Version,
    inline: Option<&[u8]>,
) -> Result<Option<DataDirectory>, DriveError> {
    let request = UploadCommit {
        staged: Location::new(volume, staged),
        object: at("k"),
        version,
        inline: inline.map(<[u8]>::to_vec),
    };
    rig.drive.commit_upload(request, &live())
}

#[test]
fn an_inline_overwrite_keeps_the_previous_record() {
    let rig = Rig::new();
    let volume = staging();
    commit_from(&rig, &volume, "u", version(0, 10), Some(b"first")).unwrap();
    let before = rig.drive.read_record(at("k"), true).unwrap();
    let replaced = commit_from(&rig, &volume, "u", next_null(), Some(b"second")).unwrap();
    assert_eq!(replaced, Some(DataDirectory::Id(DataDirId([100; 16]))));
    let backup = format!("bucket/k/{}/xl.meta.bkp", data_dir_name(100));
    assert_eq!(std::fs::read(rig.path(&backup)).unwrap(), before);
    let undo = Deletion::Remove {
        id: VersionId([0; 16]),
        restore: Some(DataDirId([100; 16])),
    };
    rig.drive.delete_version(at("k"), undo, &live()).unwrap();
    assert_eq!(rig.drive.read_record(at("k"), true).unwrap(), before);
}

#[test]
fn a_part_record_without_its_part_is_not_found() {
    let rig = Rig::new();
    rig.put("bucket/u/part.1.meta", b"one");
    std::fs::create_dir(rig.path("bucket/u/part.2")).unwrap();
    rig.put("bucket/u/part.2.meta", b"two");
    let paths = ["u/part.1.meta", "u/part.2.meta"];
    let records = rig.drive.read_part_records("bucket", &paths).unwrap();
    let missing = Err(DriveError::PartFileNotFound);
    assert_eq!(records, [missing.clone(), missing]);
}

#[test]
fn an_oldest_record_under_the_record_name_is_kept() {
    let rig = Rig::new();
    let old = b" {\"version\":\"1.0.1\"}";
    rig.put("bucket/k/xl.meta", old);
    let write = NewVersion {
        version: version(1, 10),
        inline: None,
        first: false,
    };
    let written = rig.drive.write_version(at("k"), write, &live());
    assert_eq!(written, Err(DriveError::OlderForm));
    let committed = commit_from(&rig, &staging(), "u", version(1, 10), Some(b"x"));
    assert_eq!(committed, Err(DriveError::OlderForm));
    assert_eq!(std::fs::read(rig.path("bucket/k/xl.meta")).unwrap(), old);
}

#[test]
fn cleanup_keeps_a_directory_named_as_a_version() {
    let rig = Rig::new();
    rig.write("k", version(1, 10));
    let named = format!("bucket/k/{}/part.1", data_dir_name(1));
    let orphan = format!("bucket/k/{}", data_dir_name(9));
    rig.put(&named, b"x");
    std::fs::create_dir(rig.path(&orphan)).unwrap();
    rig.drive.remove_unreferenced(at("k"), &live()).unwrap();
    assert!(rig.exists(&named));
    assert!(!rig.exists(&orphan));
}

#[test]
fn a_global_sync_follows_a_commit_when_asked() {
    let rig = Rig::new();
    let synced = DriveSettings {
        global_sync: true,
        ..settings(rig.path(""))
    };
    let drive = V1Drive::open_on(rig.files.clone(), synced, formats(&rig.fuse)).unwrap();
    let request = UploadCommit {
        staged: Location::new("bucket", "staged"),
        object: at("k"),
        version: version(1, 10),
        inline: Some(b"x".to_vec()),
    };
    rig.forget_log();
    rig.drive.commit_upload(request.clone(), &live()).unwrap();
    assert!(!rig.logged().iter().any(|call| call.starts_with("sync_file_systems")));
    rig.forget_log();
    drive.commit_upload(request, &live()).unwrap();
    let calls = rig.logged();
    let record = calls.iter().position(|call| call.starts_with("rename ") && call.ends_with("k/xl.meta"));
    let global = calls.iter().position(|call| call.starts_with("sync_file_systems"));
    assert!(record.unwrap() < global.unwrap());
}

#[test]
fn inline_data_of_a_version_marked_so_wins_over_a_part_file() {
    let rig = Rig::new();
    let mut held = object(1, 10, 6);
    held.system = Some(vec![(b"x-test-internal-inline-data".to_vec(), b"true".to_vec())]);
    rig.write_inline("k", Version::Object(Box::new(held)), Some(b"inline"));
    data_dir(&rig, "k", 1);
    assert_eq!(data(&rig, "k").as_deref(), Some(&b"inline"[..]));
}

fn entries(pairs: &[(&str, &str)]) -> Option<Vec<(Vec<u8>, Vec<u8>)>> {
    let pairs = pairs.iter().map(|(key, value)| (key.as_bytes().to_vec(), value.as_bytes().to_vec()));
    Some(pairs.collect())
}

fn with(system: &[(&str, &str)], user: &[(&str, &str)], modified_ns: i64, size: i64) -> ObjectVersion {
    let mut version = object(1, modified_ns, size);
    version.system = entries(system);
    version.user = entries(user);
    version
}

fn update(rig: &Rig, version: Version) -> Result<(), DriveError> {
    rig.drive.update_version(at("k"), version, true, &live())
}

#[test]
fn an_update_adds_to_the_metadata_of_a_version() {
    let rig = Rig::new();
    let stored = with(&[("x-test-internal-one", "1")], &[("a", "1"), ("b", "2")], 10, 10);
    rig.write("k", Version::Object(Box::new(stored)));
    let request = with(&[("x-test-internal-two", "2")], &[("b", "3"), ("c", "4")], 0, 99);
    update(&rig, Version::Object(Box::new(request))).unwrap();
    let system = [("x-test-internal-one", "1"), ("x-test-internal-two", "2")];
    let user = [("a", "1"), ("b", "3"), ("c", "4")];
    let merged = with(&system, &user, 10, 10);
    assert_eq!(read(&rig, "k", 1), Ok(Version::Object(Box::new(merged))));
    let mut timed = with(&[], &[], 20, 10);
    timed.system = None;
    update(&rig, Version::Object(Box::new(timed))).unwrap();
    assert_eq!(read(&rig, "k", 1).unwrap().modified_ns(), 20);
}

#[test]
fn an_update_of_another_kind_of_version_changes_nothing() {
    let rig = Rig::new();
    let mut gone = marker(1, 10);
    gone.system = entries(&[("x-test-internal-one", "1")]);
    rig.write("k", Version::DeleteMarker(gone));
    let mut more = marker(1, 10);
    more.system = entries(&[("x-test-internal-two", "2")]);
    update(&rig, Version::DeleteMarker(more)).unwrap();
    let both = entries(&[("x-test-internal-one", "1"), ("x-test-internal-two", "2")]);
    assert_eq!(read(&rig, "k", 1).unwrap().system(), both.unwrap());
    assert_eq!(update(&rig, version(1, 10)), Err(DriveError::FileCorrupt));
}

#[test]
fn a_written_version_leaves_the_data_it_replaces() {
    let rig = Rig::new();
    rig.write("k", version(0, 10));
    let old = data_dir(&rig, "k", 0);
    rig.write("k", next_null());
    assert!(rig.exists(&old));
}

#[test]
fn a_marker_over_the_null_version_removes_its_data() {
    let rig = Rig::new();
    rig.write("k", version(0, 10));
    let old = data_dir(&rig, "k", 0);
    rig.drive.delete_version(at("k"), mark(0, false), &live()).unwrap();
    assert!(!rig.exists(&old));
}
