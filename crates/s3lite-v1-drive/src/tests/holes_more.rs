//! More of what the cross-review of the commit found: a replaced part is never beside the record of another one, a link
//! is not followed out of the drive, and a part that is gone is not an empty answer.

use super::failures::sweep;
use super::fakes::{data_dir_name, version};
use super::review::commit;
use super::support::{Rig, at, live};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{DriveError, VersionId};

fn two_parts(rig: &Rig) {
    rig.put("bucket/s/p", b"newshard");
    rig.put("bucket/u/part.1", b"oldshard");
    rig.put("bucket/u/part.1.meta", b"oldrecord");
}

fn replace_it(rig: &Rig) {
    let _ = rig.drive.rename_part(at("s/p"), at("u/part.1"), b"newrecord");
}

fn paired(rig: &Rig) {
    let shard = std::fs::read(rig.path("bucket/u/part.1")).unwrap();
    let record = std::fs::read(rig.path("bucket/u/part.1.meta")).unwrap();
    let old = (shard.as_slice(), record.as_slice()) == (&b"oldshard"[..], &b"oldrecord"[..]);
    let new = (shard.as_slice(), record.as_slice()) == (&b"newshard"[..], &b"newrecord"[..]);
    assert!(old || new, "{shard:?} {record:?}");
}

#[test]
fn a_part_that_is_replaced_is_never_beside_the_record_of_another() {
    sweep(two_parts, replace_it, paired);
}

#[test]
fn a_part_moved_to_a_new_place_without_a_record_leaves_none_when_it_fails() {
    let rig = Rig::new();
    rig.put("bucket/s/p", b"x");
    rig.put("bucket/blocked", b"file");
    let answer = rig.drive.rename_part(at("s/p"), at("blocked/part.1"), b"record");
    assert!(answer.is_err());
    assert!(!rig.exists("bucket/blocked/part.1.meta"));
    assert!(rig.exists("bucket/s/p"));
}

#[test]
fn a_small_version_whose_part_is_gone_is_the_missing_file() {
    let rig = Rig::new();
    commit(&rig, "k", version(0, 10), false, &live()).unwrap();
    std::fs::remove_file(rig.path(&format!("bucket/k/{}/part.1", data_dir_name(100)))).unwrap();
    let answer = rig.drive.read_version(at("k"), Some(VersionId([0; 16])), true);
    assert_eq!(answer.map(|_| ()), Err(DriveError::FileNotFound));
}

#[cfg(unix)]
#[test]
fn a_link_in_a_path_is_not_followed_out_of_the_drive() {
    let rig = Rig::new();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), rig.path("bucket/evil")).unwrap();
    let write = s3lite_stored_model::NewVersion {
        version: version(1, 10),
        inline: Some(b"x".to_vec()),
        first: true,
    };
    assert_eq!(rig.drive.write_version(at("evil/k"), write, &live()), Err(DriveError::FileAccessDenied));
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
}
