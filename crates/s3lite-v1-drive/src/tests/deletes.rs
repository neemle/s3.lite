use super::fakes::{marker, version};
use super::records::{data_dir, mark, read, remove};
use super::support::{Rig, abandoned, at, live};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{Deletion, DriveError, ObjectDeletions};

#[test]
fn a_marker_over_the_null_version_takes_its_data() {
    let rig = Rig::new();
    rig.write("k", version(0, 10));
    let directory = data_dir(&rig, "k", 0);
    let over = Deletion::Mark {
        marker: marker(0, 20),
        create: false,
        free_version: None,
    };
    rig.drive.delete_version(at("k"), over, &live()).unwrap();
    assert!(!rig.exists(&directory));
    assert_eq!(rig.drive.counters().writes, 1);
}

#[test]
fn a_marker_creates_a_record_only_when_allowed() {
    let rig = Rig::new();
    let refused = rig.drive.delete_version(at("k"), mark(2, false), &live());
    assert_eq!(refused, Err(DriveError::VersionNotFound));
    rig.drive.delete_version(at("k"), mark(2, true), &live()).unwrap();
    assert!(read(&rig, "k", 2).is_ok());
}

#[test]
fn deleting_a_version_moves_its_data_after_the_record() {
    let rig = Rig::new();
    rig.write("a/k", version(1, 10));
    rig.write("a/k", version(2, 20));
    let first = data_dir(&rig, "a/k", 1);
    let second = data_dir(&rig, "a/k", 2);
    rig.drive.delete_version(at("a/k"), remove(1), &live()).unwrap();
    assert!(!rig.exists(&first) && rig.exists(&second));
    rig.drive.delete_version(at("a/k"), remove(2), &live()).unwrap();
    assert!(!rig.exists("bucket/a"));
    assert!(rig.exists("bucket"));
    assert_eq!(rig.drive.counters().deletes, 2);
}

#[test]
fn a_version_that_is_not_there_is_not_deleted() {
    let rig = Rig::new();
    let none = rig.drive.delete_version(at("k"), remove(1), &live());
    assert_eq!(none, Err(DriveError::VersionNotFound));
    rig.write("k", version(1, 10));
    let other = rig.drive.delete_version(at("k"), remove(2), &live());
    assert_eq!(other, Err(DriveError::VersionNotFound));
    let canceled = rig.drive.delete_version(at("k"), remove(1), &abandoned());
    assert_eq!(canceled, Err(DriveError::Canceled));
    assert!(read(&rig, "k", 1).is_ok());
}

#[test]
fn several_objects_are_deleted_with_one_outcome_each() {
    let rig = Rig::new();
    rig.write("one", version(1, 10));
    rig.write("two", version(1, 10));
    rig.write("two", version(2, 20));
    let request = |path: &str, deletions| ObjectDeletions {
        path: path.to_string(),
        deletions,
    };
    let objects = vec![
        request("one", vec![remove(1), remove(9)]),
        request("two", vec![remove(1), mark(3, false)]),
        request("none", vec![remove(1)]),
        request("made", vec![mark(3, true)]),
        request("refused", vec![mark(3, false)]),
        request("..", vec![]),
    ];
    let outcomes = rig.drive.delete_versions("bucket", objects, &live());
    let refused = Err(DriveError::FileNotFound);
    let climbing = Err(DriveError::FileAccessDenied);
    let absent = refused.clone();
    assert_eq!(outcomes, [Ok(()), Ok(()), absent, Ok(()), refused, climbing]);
    assert!(!rig.exists("bucket/one"));
    assert_eq!(rig.drive.counters().deletes, 2);
    assert_eq!(rig.drive.counters().writes, 2);
}

