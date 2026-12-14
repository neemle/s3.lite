//! Records that are damaged, of another form or missing, and what a record write and the cleanup keep.

use super::fakes::{data_dir_name, marker, object, version};
use super::records::{mark, read, remove};
use super::support::{Rig, at, live, settings};
use crate::{DriveSettings, V1Drive};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{
    DriveError, Location, MetadataError, NewVersion, ObjectDeletions, UnreadableVersion, UploadCommit, Version,
    VersionId, VersionKind,
};

const JSON: &[u8] = b" {\"version\":\"1.0.1\"}";

fn commit(drive: &V1Drive, inline: Option<&[u8]>) -> Result<(), DriveError> {
    let request = UploadCommit {
        staged: Location::new("bucket", "staged"),
        object: at("k"),
        version: version(1, 10),
        inline: inline.map(<[u8]>::to_vec),
        healing: false,
        free_version: None,
    };
    drive.commit_upload(request, &live()).map(|_| ())
}

#[test]
fn a_json_record_is_replaced_by_a_write_and_kept_by_all_else() {
    let rig = Rig::new();
    rig.put("bucket/k/xl.meta", JSON);
    assert_eq!(commit(&rig.drive, Some(b"x")), Err(DriveError::OlderForm));
    let updated = rig.drive.update_version(at("k"), version(1, 10), true, &live());
    assert_eq!(updated, Err(DriveError::VersionNotFound));
    assert_eq!(rig.drive.remove_unreferenced(at("k"), &live()), Ok(()));
    for deletion in [remove(1), mark(1, true)] {
        let deleted = rig.drive.delete_version(at("k"), deletion, &live());
        assert_eq!(deleted, Err(DriveError::FileCorrupt));
    }
    assert_eq!(std::fs::read(rig.path("bucket/k/xl.meta")).unwrap(), JSON);
    let write = NewVersion {
        version: version(1, 10),
        inline: None,
        first: false,
    };
    rig.drive.write_version(at("k"), write, &live()).unwrap();
    assert!(read(&rig, "k", 1).is_ok());
}

#[test]
fn a_missing_record_is_answered_by_the_version_named() {
    let rig = Rig::new();
    let updated = rig.drive.update_version(at("n"), version(0, 10), true, &live());
    assert_eq!(updated, Err(DriveError::FileNotFound));
    for (byte, answer) in [(0, DriveError::FileNotFound), (1, DriveError::VersionNotFound)] {
        for deletion in [remove(byte), mark(byte, false)] {
            assert_eq!(rig.drive.delete_version(at("n"), deletion, &live()), Err(answer));
        }
    }
    let request = ObjectDeletions {
        path: "n".to_string(),
        deletions: vec![remove(1)],
    };
    let answers = rig.drive.delete_versions("bucket", vec![request], &live());
    assert_eq!(answers, [Err(DriveError::FileNotFound)]);
}

fn sized(size: i64, directory: u8) -> Version {
    let mut written = object(1, 10, size);
    written.data_dir.0 = [directory; 16];
    Version::Object(Box::new(written))
}

#[test]
fn a_record_write_without_data_keeps_the_inline_entry() {
    let rig = Rig::new();
    rig.write_inline("k", sized(10, 101), Some(b"inline"));
    rig.write("k", sized(10, 9));
    rig.doctor("k", |journal| assert_eq!(journal.inline[0].shard, b"inline"));
    rig.write("k", sized(0, 8));
    rig.doctor("k", |journal| {
        assert_eq!(journal.inline.len(), 1);
        assert!(journal.inline[0].shard.is_empty());
    });
}

#[test]
fn only_the_identity_of_an_object_version_protects_a_directory() {
    let rig = Rig::new();
    rig.write_inline("k", version(1, 10), Some(b"inline"));
    rig.write("k", Version::DeleteMarker(marker(2, 20)));
    rig.doctor("k", |journal| journal.inline[0].key = vec![101; 16]);
    rig.put(&format!("bucket/k/{}/part.1", data_dir_name(2)), b"x");
    rig.put(&format!("bucket/k/{}/part.1", data_dir_name(1)), b"x");
    rig.drive.remove_unreferenced(at("k"), &live()).unwrap();
    assert!(rig.exists(&format!("bucket/k/{}", data_dir_name(1))));
    assert!(!rig.exists(&format!("bucket/k/{}", data_dir_name(2))));
    assert_eq!(rig.entries(".test.sys/tmp/.trash"), 0);
    rig.doctor("k", |journal| assert_eq!(journal.inline.len(), 1));
}

#[test]
fn a_cleanup_that_cannot_list_the_names_fails() {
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
    let cleaned = rig.drive.remove_unreferenced(at("k"), &live());
    assert_eq!(cleaned, Err(DriveError::FileCorrupt));
    rig.put("bucket/k/xl.meta", b"XLbroken");
    let damaged = rig.drive.remove_unreferenced(at("k"), &live());
    assert_eq!(damaged, Err(DriveError::FileCorrupt));
}

#[test]
fn a_failed_commit_is_followed_by_the_global_sync_too() {
    let rig = Rig::new();
    let synced = DriveSettings {
        global_sync: true,
        ..settings(rig.path(""))
    };
    let drive = V1Drive::open_on(rig.files.clone(), synced, super::support::formats(&rig.fuse)).unwrap();
    rig.put("bucket/k/xl.json", b"{}");
    rig.forget_log();
    assert_eq!(commit(&drive, None), Err(DriveError::OlderForm));
    assert!(rig.logged().iter().any(|call| call == "sync_file_systems"));
    assert!(read(&rig, "k", 1).is_err());
}

#[test]
fn an_object_is_not_updated_into_a_delete_marker() {
    let rig = Rig::new();
    rig.write("k", version(1, 10));
    let mut update = marker(1, 20);
    update.system = Some(vec![(b"k".to_vec(), b"v".to_vec())]);
    let answer = rig.drive.update_version(at("k"), Version::DeleteMarker(update), true, &live());
    assert_eq!(answer, Err(DriveError::FileCorrupt));
    let request = ObjectDeletions {
        path: "k".to_string(),
        deletions: vec![remove(2)],
    };
    let before = rig.drive.read_record(at("k"), true).unwrap();
    assert_eq!(rig.drive.delete_versions("bucket", vec![request], &live()), [Ok(())]);
    assert_eq!(rig.drive.read_record(at("k"), true).unwrap(), before);
}
