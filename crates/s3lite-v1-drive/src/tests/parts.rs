use super::fakes::{data_dir_name, object};
use super::support::{Rig, at};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{DriveError, Location, ObjectVersion, PartState};

fn three_parts() -> ObjectVersion {
    let mut version = object(1, 10, 30);
    version.parts.numbers = vec![1, 2, 3];
    version.parts.stored_sizes = vec![10, 10, 10];
    version
}

fn put_part(rig: &Rig, number: u32, bytes: &[u8]) {
    let path = format!("bucket/k/{}/part.{number}", data_dir_name(101));
    rig.put(&path, bytes);
}

#[test]
fn a_size_check_reads_lengths_only() {
    let rig = Rig::new();
    put_part(&rig, 1, b"123456789");
    put_part(&rig, 2, b"1234");
    let states = rig.drive.check_parts(at("k"), &three_parts(), None).unwrap();
    assert_eq!(states, [PartState::Sound, PartState::FileCorrupt, PartState::FileNotFound]);
}

#[test]
fn a_verification_reads_every_hash() {
    let rig = Rig::new();
    put_part(&rig, 1, b"123456789");
    put_part(&rig, 2, b"12345678\xff");
    std::fs::create_dir_all(rig.path(&format!("bucket/k/{}/part.3", data_dir_name(101)))).unwrap();
    let states = rig.drive.verify_parts(at("k"), &three_parts(), None).unwrap();
    assert_eq!(states, [PartState::Sound, PartState::FileCorrupt, PartState::FileNotFound]);
}

#[test]
fn a_shard_held_with_the_record_is_verified_in_full() {
    let rig = Rig::new();
    let version = object(1, 10, 10);
    let sound = rig.drive.check_parts(at("k"), &version, Some(b"123456789"));
    assert_eq!(sound, Ok(vec![PartState::Sound]));
    let short = rig.drive.check_parts(at("k"), &version, Some(b"1"));
    assert_eq!(short, Ok(vec![PartState::FileCorrupt]));
}

#[test]
fn what_cannot_be_judged_is_unknown() {
    let rig = Rig::new();
    let mut version = object(1, 10, 10);
    version.parts.numbers = vec![-1, 1];
    let states = rig.drive.check_parts(at("k"), &version, None);
    assert_eq!(states, Ok(vec![PartState::Unknown, PartState::Unknown]));
}

#[test]
fn a_missing_volume_is_the_answer_of_every_part() {
    let rig = Rig::new();
    let elsewhere = Location::new("nowhere", "k");
    let states = rig.drive.check_parts(elsewhere, &three_parts(), None);
    assert_eq!(states, Ok(vec![PartState::VolumeNotFound; 3]));
    let climbing = rig.drive.check_parts(at(".."), &three_parts(), None);
    assert_eq!(climbing, Err(DriveError::FileAccessDenied));
}

#[test]
fn part_records_answer_one_by_one() {
    let rig = Rig::new();
    rig.put("bucket/u/part.1", b"data");
    rig.put("bucket/u/part.1.meta", b"one");
    let paths = ["u/part.1.meta", "u/part.2.meta", ".."];
    let records = rig.drive.read_part_records("bucket", &paths).unwrap();
    let missing = Err(DriveError::PartFileNotFound);
    let climbing = Err(DriveError::FileAccessDenied);
    assert_eq!(records, [Ok(b"one".to_vec()), missing, climbing]);
    let elsewhere = rig.drive.read_part_records("nowhere", &paths);
    assert_eq!(elsewhere, Err(DriveError::VolumeNotFound));
}

#[test]
fn a_shard_the_coder_finds_missing_is_not_found() {
    let rig = Rig::new();
    put_part(&rig, 1, b"");
    let states = rig.drive.verify_parts(at("k"), &object(1, 10, 10), None);
    assert_eq!(states, Ok(vec![PartState::FileNotFound]));
}
