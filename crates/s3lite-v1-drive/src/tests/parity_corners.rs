//! The corners and the failures of what the drive keeps.

use super::failures::{nothing, sweep};
use super::fakes::{SYSTEM, TRANSITION, data_dir_name, object, version};
use super::records::{id, old_form, read};
use super::support::{Rig, at, live};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{
    DataDirId, DataDirectory, Deletion, DriveError, Location, MetadataError, ObjectDeletions, UnreadableVersion, UploadCommit,
    Version, VersionId, VersionKind,
};

fn commit_over_converted(rig: &Rig) -> Result<Option<DataDirectory>, DriveError> {
    let mut next = object(0, 40, 10);
    next.data_dir = DataDirId([7; 16]);
    let volume = format!("{SYSTEM}/tmp");
    let request = UploadCommit {
        staged: Location::new(&volume, "u"),
        object: at("a/k"),
        version: Version::Object(Box::new(next)),
        inline: None,
        healing: false,
        free_version: None,
    };
    rig.drive.commit_upload(request, &live())
}

fn converted(rig: &Rig) {
    rig.write("a/k", old_form(0, b"legacy"));
    rig.put(&format!("{SYSTEM}/tmp/u/{}/part.1", data_dir_name(7)), b"new");
}

#[test]
fn a_converted_directory_that_is_not_here_is_made_for_the_copy() {
    let rig = Rig::new();
    converted(&rig);
    let named = Some(DataDirectory::Named(b"legacy".to_vec()));
    assert_eq!(commit_over_converted(&rig), Ok(named));
    let act: fn(&Rig) = |rig| {
        let _ = commit_over_converted(rig);
    };
    sweep(converted, act, nothing);
}

fn expired_twice(rig: &Rig) {
    let mut moved = object(1, 10, 10);
    moved.system = Some(vec![(TRANSITION.to_vec(), b"complete".to_vec())]);
    moved.user = None;
    rig.write("a/k", Version::Object(Box::new(moved)));
}

#[test]
fn an_expiry_fails_as_a_whole() {
    let act: fn(&Rig) = |rig| {
        let expire = Deletion::ExpireRestored { id: id(1) };
        let _ = rig.drive.delete_version(at("a/k"), expire.clone(), &live());
        let objects = vec![ObjectDeletions {
            path: "a/k".to_string(),
            deletions: vec![expire],
        }];
        let _ = rig.drive.delete_versions("bucket", objects, &live());
    };
    sweep(expired_twice, act, nothing);
}

#[test]
fn reading_a_part_record_fails_with_its_part() {
    let setup: fn(&Rig) = |rig| {
        rig.put("bucket/u/part.1", b"data");
        rig.put("bucket/u/part.1.meta", b"one");
    };
    let act: fn(&Rig) = |rig| {
        let _ = rig.drive.read_part_records("bucket", &["u/part.1.meta"]);
    };
    sweep(setup, act, nothing);
}

#[test]
fn a_key_that_is_not_internal_is_matched_as_written() {
    let rig = Rig::new();
    let mut stored = object(1, 10, 10);
    stored.system = Some(vec![(b"plain".to_vec(), b"1".to_vec())]);
    rig.write("k", Version::Object(Box::new(stored.clone())));
    stored.system = Some(vec![(b"plain".to_vec(), b"2".to_vec())]);
    let request = Version::Object(Box::new(stored));
    rig.drive.update_version(at("k"), request.clone(), true, &live()).unwrap();
    assert_eq!(read(&rig, "k", 1), Ok(request));
}

#[test]
fn a_version_that_cannot_be_read_is_not_updated() {
    let rig = Rig::new();
    rig.write("k", version(1, 10));
    rig.doctor("k", |journal| {
        journal.versions[0].version = Version::Unreadable(UnreadableVersion {
            id: VersionId([1; 16]),
            modified_ns: 10,
            kind: VersionKind::Object,
            reason: MetadataError::Corrupt("body"),
            body: Vec::new(),
        });
    });
    let answer = rig.drive.update_version(at("k"), version(1, 10), true, &live());
    assert_eq!(answer, Err(DriveError::FileCorrupt));
}

#[test]
fn a_name_that_is_no_part_record_is_read_as_it_is() {
    let rig = Rig::new();
    rig.put("bucket/u/note", b"text");
    let records = rig.drive.read_part_records("bucket", &["u/note"]).unwrap();
    assert_eq!(records, [Ok(b"text".to_vec())]);
}
