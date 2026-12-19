//! The corners the other tests do not reach.

use super::fakes::{SYSTEM, TRANSITION, data_dir_name, marker, object, version};
use super::support::{Rig, abandoned, at, live};
use crate::files::Files;
use crate::local::LocalFiles;
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{
    DataDirId, DataDirectory, Deletion, DriveError, LegacyObject, LegacyVersion, Location, MetadataError, NewVersion,
    UnreadableVersion, UploadCommit, Version, VersionId, VersionKind, WalkKind, WalkRequest,
};
use std::io::ErrorKind;

fn multipart() -> String {
    format!("{SYSTEM}/multipart")
}

fn old_form(directory: &[u8]) -> Version {
    let old = LegacyVersion {
        id: VersionId([0; 16]),
        modified_ns: 5,
        object: LegacyObject {
            data_dir: directory.to_vec(),
            ..LegacyObject::default()
        },
        body: Vec::new(),
    };
    Version::Legacy(Box::new(old))
}

fn commit(rig: &Rig, staged: &str, version: Version) -> Result<Option<DataDirectory>, DriveError> {
    let request = UploadCommit {
        staged: Location::new(staged, "u"),
        object: at("k"),
        version,
        inline: None,
        healing: false,
        free_version: None,
    };
    rig.drive.commit_upload(request, &live())
}

fn restore(byte: u8) -> Deletion {
    Deletion::Remove {
        id: VersionId([0; 16]),
        restore: Some(DataDirectory::Id(DataDirId([byte; 16]))),
        free_version: None,
    }
}

#[test]
fn a_volume_name_that_climbs_is_no_volume() {
    let rig = Rig::new();
    let climbing = rig.drive.read_all(Location::new("..", "a"));
    assert_eq!(climbing, Err(DriveError::VolumeNotFound));
}

#[test]
fn a_commit_needs_its_staging_volume_and_a_usable_data_directory() {
    let rig = Rig::new();
    let lost = commit(&rig, "nowhere", version(0, 10));
    assert_eq!(lost, Err(DriveError::VolumeNotFound));
    let unusable = commit(&rig, "bucket", old_form(b"a.b"));
    assert_eq!(unusable, Err(DriveError::InvalidArgument));
}

#[test]
fn a_commit_over_a_converted_version_keeps_a_copy_of_the_record_in_its_directory() {
    let staged = format!("{SYSTEM}/tmp");
    for (name, replaced) in [(&b"legacy"[..], true), (b"../x", false)] {
        let rig = Rig::new();
        rig.write("k", old_form(name));
        rig.put("bucket/k/legacy/part.1", b"x");
        rig.put(&format!("{staged}/u/{}/part.1", data_dir_name(100)), b"new");
        let answer = commit(&rig, &staged, version(0, 20)).unwrap();
        assert_eq!(answer, replaced.then(|| DataDirectory::Named(name.to_vec())));
        assert_eq!(rig.exists("bucket/k/legacy/xl.meta.bkp"), replaced);
    }
}

#[test]
fn an_abandoned_take_back_leaves_the_record() {
    let rig = Rig::new();
    rig.write("k", version(0, 10));
    let answer = rig.drive.delete_version(at("k"), restore(9), &abandoned());
    assert_eq!(answer, Err(DriveError::Canceled));
    assert!(rig.exists("bucket/k/xl.meta"));
}

#[test]
fn nothing_is_counted_below_the_system_directory() {
    let rig = Rig::new();
    let volume = multipart();
    let upload = Location::new(&volume, "h/u");
    let mark = Deletion::Mark {
        marker: marker(1, 10),
        create: true,
        free_version: None,
    };
    rig.drive.delete_version(upload, mark, &live()).unwrap();
    let other = Location::new(&volume, "h/v");
    let write = NewVersion {
        version: version(0, 10),
        inline: None,
        first: true,
    };
    rig.drive.write_version(other, write, &live()).unwrap();
    rig.put(&format!("{volume}/h/v/{}/xl.meta.bkp", data_dir_name(9)), b"XL0");
    rig.drive.delete_version(other, restore(9), &live()).unwrap();
    assert_eq!(rig.drive.counters().writes, 0);
}

#[test]
fn a_root_that_cannot_be_examined_is_named() {
    let rig = Rig::new();
    std::fs::remove_file(rig.path(&format!("{SYSTEM}/format.json"))).unwrap();
    *rig.files.kind.lock().unwrap() = ErrorKind::PermissionDenied;
    rig.fuse.arm(1);
    assert_eq!(rig.drive.drive_id(), Err(DriveError::FileAccessDenied));
}

#[test]
fn a_version_that_cannot_be_read_is_reported_and_cleans_nothing() {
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
    let read = rig.drive.read_version(at("k"), None, false);
    assert_eq!(read.err(), Some(DriveError::FileCorrupt));
    let orphan = format!("bucket/k/{}", data_dir_name(9));
    std::fs::create_dir(rig.path(&orphan)).unwrap();
    let cleaned = rig.drive.remove_unreferenced(at("k"), &live());
    assert_eq!(cleaned, Err(DriveError::FileCorrupt));
    assert!(rig.exists(&orphan));
}

#[test]
fn an_inline_entry_nobody_reads_is_dropped() {
    let rig = Rig::new();
    rig.write_inline("k", Version::Object(Box::new(object(1, 10, 6))), Some(b"inline"));
    rig.orphan_inline("k");
    rig.drive.remove_unreferenced(at("k"), &live()).unwrap();
    rig.doctor("k", |journal| {
        assert_eq!(journal.inline.len(), 1);
        assert_eq!(journal.inline[0].shard, b"inline");
    });
}

#[test]
fn the_caller_ends_a_walk_at_a_prefix() {
    let rig = Rig::new();
    rig.write("d/x", version(1, 10));
    let request = WalkRequest {
        volume: "bucket".to_string(),
        base: String::new(),
        recursive: true,
        filter_prefix: String::new(),
        forward_to: String::new(),
        limit: 0,
        report_not_found: false,
    };
    let answer = rig.drive.walk(&request, &mut |entry| {
        assert_eq!(entry.kind, WalkKind::Prefix);
        Err(DriveError::Canceled)
    });
    assert_eq!(answer, Err(DriveError::Canceled));
}

#[test]
fn pruning_stops_at_what_is_not_below_the_top() {
    let rig = Rig::new();
    std::fs::create_dir(rig.path("outside")).unwrap();
    rig.drive.prune(&rig.path("outside"), &rig.path("bucket"));
    assert!(rig.exists("outside"));
}

#[test]
fn a_file_that_cannot_be_opened_or_positioned_fails() {
    let rig = Rig::new();
    rig.put("bucket/f", b"x");
    assert!(LocalFiles.open(&rig.path("bucket/none"), 0).is_err());
    assert!(LocalFiles.open(&rig.path("bucket/f"), u64::MAX).is_err());
}

#[test]
fn a_version_with_any_transition_status_brings_no_part() {
    let rig = Rig::new();
    let mut pending = object(1, 10, 10);
    let other = (b"x-test-internal-other".to_vec(), Vec::new());
    pending.system = Some(vec![other, (TRANSITION.to_vec(), b"pending".to_vec())]);
    rig.write("k", Version::Object(Box::new(pending)));
    rig.put(&format!("bucket/k/{}/part.1", data_dir_name(101)), b"12345");
    let read = rig.drive.read_version(at("k"), None, true).unwrap();
    assert_eq!(read.data, None);
}

#[test]
fn what_follows_the_inline_data_is_left_out_with_it() {
    let rig = Rig::new();
    rig.write("k", version(1, 10));
    rig.doctor("k", |journal| journal.inline_tail = vec![1]);
    let whole = rig.drive.read_record(at("k"), true).unwrap();
    assert_ne!(rig.drive.read_record(at("k"), false).unwrap(), whole);
}
