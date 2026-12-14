//! Staging, healing, expiry of restored copies and renamed parts.

use super::fakes::{SYSTEM, TRANSITION, data_dir_name, object, version};
use super::records::{data_dir, id, read};
use super::support::{Rig, at, live};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{
    DataDirId, Deletion, DriveError, Location, ObjectDeletions, UploadCommit, Version,
};
use std::io::ErrorKind;

fn commit(rig: &Rig, volume: &str, staged: &str, version: Version) {
    let request = UploadCommit {
        staged: Location::new(volume, staged),
        object: at("k"),
        version,
        inline: None,
    };
    rig.drive.commit_upload(request, &live()).unwrap();
}

#[test]
fn a_staging_directory_goes_only_when_it_is_empty() {
    let rig = Rig::new();
    let volume = format!("{SYSTEM}/tmp");
    let part = format!("{volume}/u/{}/part.1", data_dir_name(101));
    rig.put(&part, b"new");
    let left = format!("{volume}/u/left");
    rig.put(&left, b"x");
    commit(&rig, &volume, "u", version(1, 10));
    assert!(rig.exists(&left));
    let uploads = format!("{SYSTEM}/multipart");
    rig.put(&format!("{uploads}/h/u/{}/part.1", data_dir_name(102)), b"new");
    rig.put(&format!("{uploads}/h/u/left"), b"x");
    commit(&rig, &uploads, "h/u", version(2, 20));
    assert!(!rig.exists(&format!("{uploads}/h/u")));
}

#[test]
fn a_heal_takes_the_place_of_damaged_data() {
    let rig = Rig::new();
    rig.write("k", version(1, 10));
    let kept = data_dir(&rig, "k", 1);
    let volume = format!("{SYSTEM}/tmp");
    rig.put(&format!("{volume}/u/{}/part.1", data_dir_name(101)), b"healed");
    commit(&rig, &volume, "u", version(1, 10));
    assert_eq!(std::fs::read(rig.path(&format!("{kept}/part.1"))).unwrap(), b"healed");
    assert_eq!(rig.entries(&format!("{SYSTEM}/tmp/.trash")), 1);
}

#[test]
fn a_commit_without_its_staged_data_leaves_what_is_there() {
    let rig = Rig::new();
    rig.write("k", version(1, 10));
    let kept = data_dir(&rig, "k", 1);
    let volume = format!("{SYSTEM}/tmp");
    let request = UploadCommit {
        staged: Location::new(&volume, "u"),
        object: at("k"),
        version: version(1, 10),
        inline: None,
    };
    let answer = rig.drive.commit_upload(request, &live());
    assert_eq!(answer, Err(DriveError::FileNotFound));
    assert!(rig.exists(&format!("{kept}/part.1")));
}

fn restored(byte: u8, moved: bool) -> Version {
    let mut restored = object(byte, 10, 10);
    let status = if moved { &b"complete"[..] } else { b"pending" };
    restored.system = Some(vec![(TRANSITION.to_vec(), status.to_vec())]);
    let keys = ["X-Amz-Restore-Expiry-Days", "x-amz-restore", "etag", "X-Amz-Restore-Request-Date"];
    restored.user = Some(keys.iter().map(|key| (key.as_bytes().to_vec(), b"v".to_vec())).collect());
    Version::Object(Box::new(restored))
}

fn expire(byte: u8) -> Deletion {
    Deletion::ExpireRestored { id: id(byte) }
}

fn user_keys(rig: &Rig, byte: u8) -> Vec<Vec<u8>> {
    let Ok(Version::Object(object)) = read(rig, "k", byte) else {
        return Vec::new();
    };
    object.user.unwrap().into_iter().map(|(key, _)| key).collect()
}

#[test]
fn an_expired_restore_loses_its_headers_and_its_data() {
    let rig = Rig::new();
    rig.write("k", restored(1, true));
    let copy = data_dir(&rig, "k", 1);
    rig.drive.delete_version(at("k"), expire(1), &live()).unwrap();
    assert_eq!(user_keys(&rig, 1), [b"etag".to_vec()]);
    assert!(!rig.exists(&copy));
    let missing = rig.drive.delete_version(at("k"), expire(2), &live());
    assert_eq!(missing, Err(DriveError::VersionNotFound));
    assert_eq!(rig.drive.counters().deletes, 0);
}

#[test]
fn data_that_has_not_moved_is_never_expired() {
    let rig = Rig::new();
    rig.write("k", restored(1, false));
    let data = data_dir(&rig, "k", 1);
    let refused = rig.drive.delete_version(at("k"), expire(1), &live());
    assert_eq!(refused, Err(DriveError::InvalidArgument));
    assert!(rig.exists(&data));
    assert_eq!(user_keys(&rig, 1).len(), 4);
}

#[test]
fn copies_that_share_data_keep_it_when_one_expires() {
    let rig = Rig::new();
    rig.write("k", restored(1, true));
    let Version::Object(mut twin) = restored(2, true) else {
        return;
    };
    twin.data_dir = DataDirId([101; 16]);
    rig.write("k", Version::Object(twin));
    let shared = data_dir(&rig, "k", 1);
    let request = ObjectDeletions {
        path: "k".to_string(),
        deletions: vec![expire(9), expire(1)],
    };
    let answers = rig.drive.delete_versions("bucket", vec![request], &live());
    assert_eq!(answers, [Ok(())]);
    assert_eq!(user_keys(&rig, 1), [b"etag".to_vec()]);
    assert!(rig.exists(&shared));
}

#[test]
fn a_part_that_vanishes_before_its_rename_is_an_unknown_upload() {
    let mut renames = 0;
    for calls in 0..12 {
        let rig = Rig::new();
        rig.put("bucket/s/p", b"part");
        rig.forget_log();
        *rig.files.kind.lock().unwrap() = ErrorKind::NotFound;
        rig.fuse.arm(calls);
        let answer = rig.drive.rename_part(at("s/p"), at("u/part.1"), b"m");
        if rig.logged().last().is_some_and(|call| call.starts_with("rename ")) {
            assert_eq!(answer, Err(DriveError::UploadNotFound));
            renames += 1;
        }
    }
    assert_eq!(renames, 1);
}
