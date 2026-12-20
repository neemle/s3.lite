use super::fakes::{Fuse, SYSTEM};
use super::support::{Rig, faulty, formats, put_file, settings};
use crate::{DriveSettings, V1Drive};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{DriveError, DriveId, DrivePosition};
use std::io::ErrorKind;
use std::path::PathBuf;

fn reopen(rig: &Rig) -> Result<V1Drive, DriveError> {
    V1Drive::open_on(rig.files.clone(), settings(rig.path("")), formats(&rig.fuse))
}

fn record() -> String {
    format!("{SYSTEM}/format.json")
}

#[test]
fn a_new_directory_becomes_an_unformatted_drive() {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("new");
    let drive = V1Drive::open(settings(root.clone()), formats(&Fuse::quiet())).unwrap();
    for directory in ["tmp/.trash", "multipart", "buckets", "config"] {
        assert!(root.join(SYSTEM).join(directory).is_dir());
    }
    assert_eq!(drive.drive_id(), Err(DriveError::Unformatted));
    assert_eq!(drive.healing(), Ok(true));
    assert_eq!(drive.counters().writes, 0);
}

#[test]
fn opening_clears_what_the_last_run_left() {
    let rig = Rig::new();
    rig.put(&format!("{SYSTEM}/tmp/abc/xl.meta"), b"x");
    rig.put(&format!("{SYSTEM}/tmp-old/def/xl.meta"), b"x");
    rig.put(".writable-check-1.tmp", b"x");
    rig.put("unrelated.tmp", b"x");
    rig.put(&format!("{SYSTEM}/buckets/bucket/.metacache/1/block"), b"x");
    reopen(&rig).unwrap();
    assert!(!rig.exists(&format!("{SYSTEM}/tmp/abc")));
    assert!(!rig.exists(&format!("{SYSTEM}/tmp-old")));
    assert!(!rig.exists(".writable-check-1.tmp"));
    assert!(rig.exists("unrelated.tmp"));
    assert!(!rig.exists(&format!("{SYSTEM}/buckets/bucket/.metacache")));
}

#[test]
fn the_system_directory_of_another_product_refuses_the_drive() {
    let rig = Rig::new();
    rig.put(".sys/x", b"");
    reopen(&rig).unwrap();
    std::fs::create_dir(rig.path(".other.sys")).unwrap();
    assert_eq!(reopen(&rig).err(), Some(DriveError::ForeignSystemDirectory));
}

#[test]
fn a_file_is_no_drive() {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("file");
    put_file(&root, b"x");
    let answer = V1Drive::open(settings(root), formats(&Fuse::quiet()));
    assert_eq!(answer.err(), Some(DriveError::NotADirectory));
}

#[test]
fn a_drive_stands_where_its_record_says() {
    let rig = Rig::new();
    let moved = DriveSettings {
        position: Some(DrivePosition { set: 0, drive: 1 }),
        ..settings(rig.path(""))
    };
    let answer = V1Drive::open_on(rig.files.clone(), moved, formats(&rig.fuse));
    assert_eq!(answer.err(), Some(DriveError::InconsistentDrive));
    let anywhere = DriveSettings {
        position: None,
        ..settings(rig.path(""))
    };
    assert!(V1Drive::open_on(rig.files.clone(), anywhere, formats(&rig.fuse)).is_ok());
}

#[test]
fn a_record_that_cannot_be_parsed_is_a_corrupted_format() {
    let rig = Rig::new();
    rig.put(&record(), b"nonsense");
    assert_eq!(reopen(&rig).err(), Some(DriveError::CorruptedFormat));
    assert_eq!(rig.drive.drive_id(), Err(DriveError::CorruptedFormat));
}

#[test]
fn the_identity_follows_the_record() {
    let rig = Rig::new();
    let first = Ok(DriveId("a".to_string()));
    assert_eq!(rig.drive.drive_id(), first);
    rig.forget_log();
    assert_eq!(rig.drive.drive_id(), first);
    assert!(rig.logged().iter().all(|call| !call.starts_with("read ")));
    rig.put(&record(), b"drive:b");
    let file = std::fs::File::options().write(true).open(rig.path(&record())).unwrap();
    file.set_modified(std::time::SystemTime::UNIX_EPOCH).unwrap();
    assert_eq!(rig.drive.drive_id(), Err(DriveError::InconsistentDrive));
}

#[test]
fn a_drive_that_is_gone_or_unformatted_says_so() {
    let rig = Rig::new();
    std::fs::remove_file(rig.path(&record())).unwrap();
    assert_eq!(rig.drive.drive_id(), Err(DriveError::Unformatted));
    std::fs::remove_dir_all(rig.path("")).unwrap();
    assert_eq!(rig.drive.drive_id(), Err(DriveError::DriveNotFound));
}

#[test]
fn healing_is_marked_by_its_progress_file() {
    let rig = Rig::new();
    assert_eq!(rig.drive.healing(), Ok(false));
    rig.put(&format!("{SYSTEM}/buckets/.healing.bin"), b"x");
    assert_eq!(rig.drive.healing(), Ok(true));
}

#[test]
fn the_failures_of_the_record_read_keep_their_meaning() {
    let rig = Rig::new();
    let expected = [
        (ErrorKind::PermissionDenied, DriveError::DriveAccessDenied),
        (ErrorKind::Other, DriveError::CorruptedBackend),
    ];
    for (kind, answer) in expected {
        *rig.files.kind.lock().unwrap() = kind;
        rig.fuse.arm(0);
        assert_eq!(rig.drive.drive_id(), Err(answer));
    }
}

#[test]
fn a_root_that_cannot_be_used_is_named() {
    let expected = [
        (ErrorKind::PermissionDenied, DriveError::DriveAccessDenied),
        (ErrorKind::AlreadyExists, DriveError::NotADirectory),
        (ErrorKind::StorageFull, DriveError::DriveFull),
    ];
    for (kind, answer) in expected {
        let base = tempfile::tempdir().unwrap();
        let fuse = Fuse::quiet();
        let files = faulty(&fuse);
        *files.kind.lock().unwrap() = kind;
        fuse.arm(0);
        let opened = V1Drive::open_on(files, settings(base.path().to_path_buf()), formats(&fuse));
        assert_eq!(opened.err(), Some(answer));
    }
}

#[test]
fn a_root_without_a_path_is_refused() {
    let answer = V1Drive::open(settings(PathBuf::new()), formats(&Fuse::quiet()));
    assert!(answer.is_err());
}
