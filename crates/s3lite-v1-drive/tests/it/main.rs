//! The drive on a real file system, through its port alone. The format ports are stand-ins: no format crate is
//! named by another.

mod fakes;

use fakes::{FakeLayout, FakeMetadata, FakeOldest, FakeShards, Fuse, data_dir_name, version};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{DriveError, Location, Removing, UploadCommit, VersionId, WalkRequest};
use s3lite_v1_drive::{DriveSettings, Formats, V1Drive};
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

fn open(root: &Path) -> V1Drive {
    let fuse = Fuse::quiet();
    let settings = DriveSettings {
        root: root.to_path_buf(),
        position: None,
        writer_stamp: 0,
        global_sync: true,
    };
    let formats = Formats {
        layout: Arc::new(FakeLayout::new(fuse.clone())),
        metadata: Arc::new(FakeMetadata::new(fuse.clone())),
        shards: Arc::new(FakeShards::new(fuse.clone())),
        oldest: Arc::new(FakeOldest::new(fuse)),
    };
    V1Drive::open(settings, formats).unwrap()
}

fn upload(drive: &V1Drive, key: &str, content: &[u8]) {
    let staging = format!("{}/tmp", fakes::SYSTEM);
    let path = format!("u/{}/part.1", data_dir_name(101));
    let size = Some(content.len() as u64);
    let mut source = content;
    drive.create_file(Location::new(&staging, &path), size, &mut source).unwrap();
    let commit = UploadCommit {
        staged: Location::new(&staging, "u"),
        object: Location::new("bucket", key),
        version: version(1, 10),
        inline: None,
        healing: false,
        free_version: None,
    };
    drive.commit_upload(commit, &AtomicBool::new(false)).unwrap();
}

fn names(drive: &V1Drive) -> Vec<String> {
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
    let walked = drive.walk(&request, &mut |entry| {
        names.push(entry.name);
        Ok(())
    });
    walked.unwrap();
    names
}

#[test]
fn an_upload_is_committed_read_listed_and_deleted() {
    let base = tempfile::tempdir().unwrap();
    let drive = open(base.path());
    drive.make_volume("bucket").unwrap();
    upload(&drive, "dir/key", b"the content");
    assert_eq!(names(&drive), ["dir/", "dir/key"]);
    let at = Location::new("bucket", "dir/key");
    let read = drive.read_version(at, Some(VersionId([1; 16])), true).unwrap();
    assert_eq!(read.data.as_deref(), Some(&b"the content"[..]));
    let part = format!("dir/key/{}/part.1", data_dir_name(101));
    let mut content = Vec::new();
    let mut stream = drive.read_stream(Location::new("bucket", &part), 4, None).unwrap();
    stream.read_to_end(&mut content).unwrap();
    assert_eq!(content, b"content");
    let tree = Removing {
        recursive: true,
        immediate: true,
    };
    drive.delete_path(at, tree).unwrap();
    assert!(names(&drive).is_empty());
}

#[test]
fn what_is_written_is_there_after_reopening() {
    let base = tempfile::tempdir().unwrap();
    let first = open(base.path());
    first.make_volume("bucket").unwrap();
    upload(&first, "key", b"kept");
    drop(first);
    let second = open(base.path());
    assert_eq!(names(&second), ["key"]);
    assert_eq!(second.drive_id(), Err(DriveError::Unformatted));
}

#[test]
fn the_counters_are_extended_attributes_of_the_format_record() {
    let base = tempfile::tempdir().unwrap();
    let system = base.path().join(fakes::SYSTEM);
    std::fs::create_dir_all(&system).unwrap();
    std::fs::write(system.join("format.json"), b"drive:a").unwrap();
    let drive = open(base.path());
    drive.make_volume("bucket").unwrap();
    upload(&drive, "key", b"one");
    assert_eq!(drive.counters().writes, 1);
    assert_eq!(open(base.path()).counters().writes, 1);
}
