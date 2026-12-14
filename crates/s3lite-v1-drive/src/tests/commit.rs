use super::fakes::{SYSTEM, data_dir_name, moved_version, object, version};
use super::support::{Rig, abandoned, at, live};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{DataDirId, DataDirectory, Deletion, DriveError, Location, UploadCommit, Version, VersionId};

fn staging() -> String {
    format!("{SYSTEM}/tmp")
}

/// Stages a shard and commits it as `version` of `key`.
fn commit(rig: &Rig, key: &str, version: Version) -> Result<Option<DataDirectory>, DriveError> {
    if let Some(DataDirectory::Id(data)) = version.data_dir() {
        rig.put(&format!("{}/u/{}/part.1", staging(), data_dir_name(data.0[0])), b"shard");
    }
    let volume = staging();
    let request = UploadCommit {
        staged: Location::new(&volume, "u"),
        object: at(key),
        version,
        inline: None,
        healing: false,
        free_version: Some(VersionId([77; 16])),
    };
    rig.drive.commit_upload(request, &live())
}

fn next_null() -> Version {
    let mut next = object(0, 20, 10);
    next.data_dir = DataDirId([7; 16]);
    Version::Object(Box::new(next))
}

fn part(key: &str, byte: u8) -> String {
    format!("bucket/{key}/{}/part.1", data_dir_name(byte.wrapping_add(100)))
}

#[test]
fn a_commit_renames_the_data_in_and_counts() {
    let rig = Rig::new();
    assert_eq!(commit(&rig, "a/k", version(0, 10)), Ok(None));
    assert!(rig.exists(&part("a/k", 0)));
    assert!(!rig.exists(&format!("{}/u", staging())));
    assert_eq!(rig.drive.counters().writes, 1);
}

#[test]
fn an_overwrite_keeps_the_previous_record_beside_the_replaced_data() {
    let rig = Rig::new();
    commit(&rig, "k", version(0, 10)).unwrap();
    let before = rig.drive.read_record(at("k"), true).unwrap();
    let replaced = commit(&rig, "k", next_null()).unwrap();
    assert_eq!(replaced, Some(DataDirectory::Id(DataDirId([100; 16]))));
    let backup = format!("bucket/k/{}/xl.meta.bkp", data_dir_name(100));
    assert_eq!(std::fs::read(rig.path(&backup)).unwrap(), before);
    assert!(rig.exists(&part("k", 0)));
}

#[test]
fn a_replaced_directory_that_is_not_here_still_gets_the_record() {
    let rig = Rig::new();
    commit(&rig, "k", version(0, 10)).unwrap();
    std::fs::remove_dir_all(rig.path(&format!("bucket/k/{}", data_dir_name(100)))).unwrap();
    let replaced = commit(&rig, "k", next_null());
    assert_eq!(replaced, Ok(Some(DataDirectory::Id(DataDirId([100; 16])))));
    assert!(rig.exists(&format!("bucket/k/{}/xl.meta.bkp", data_dir_name(100))));
}

#[test]
fn a_commit_is_taken_back() {
    let rig = Rig::new();
    commit(&rig, "k", version(0, 10)).unwrap();
    commit(&rig, "k", next_null()).unwrap();
    let undo = Deletion::Remove {
        id: VersionId([0; 16]),
        restore: Some(DataDirId([100; 16])),
        free_version: None,
    };
    rig.drive.delete_version(at("k"), undo, &live()).unwrap();
    let back = rig.drive.read_version(at("k"), None, false).unwrap();
    assert_eq!(back.version.modified_ns(), 10);
    assert!(!rig.exists(&format!("bucket/k/{}", data_dir_name(7))));
    assert_eq!(rig.drive.counters().writes, 1);
}

#[test]
fn the_steps_come_in_the_order_of_the_commit() {
    let rig = Rig::new();
    commit(&rig, "k", version(0, 10)).unwrap();
    rig.forget_log();
    commit(&rig, "k", next_null()).unwrap();
    let calls = rig.logged();
    let place = |start: &str, end: &str| {
        calls.iter().position(|call| call.starts_with(start) && call.ends_with(end)).unwrap()
    };
    let staged = place("sync ", "u/xl.meta");
    let data = place("rename ", &data_dir_name(7));
    let backup = place("sync ", "xl.meta.bkp");
    let record = place("rename ", "k/xl.meta");
    assert!(staged < data && data < backup && backup < record);
}

#[test]
fn an_inline_commit_has_no_data_to_rename() {
    let rig = Rig::new();
    let volume = staging();
    let request = UploadCommit {
        staged: Location::new(&volume, "u"),
        object: at("k"),
        version: version(1, 10),
        inline: Some(b"shard".to_vec()),
        healing: false,
        free_version: None,
    };
    assert_eq!(rig.drive.commit_upload(request.clone(), &live()), Ok(None));
    let read = rig.drive.read_version(at("k"), None, true).unwrap();
    assert_eq!(read.data.as_deref(), Some(&b"shard"[..]));
    let again = rig.drive.commit_upload(request, &abandoned());
    assert_eq!(again, Err(DriveError::Canceled));
}

#[test]
fn a_moved_null_version_leaves_a_free_version() {
    let rig = Rig::new();
    commit(&rig, "k", moved_version(0, 10)).unwrap();
    commit(&rig, "k", next_null()).unwrap();
    let latest = rig.drive.read_version(at("k"), None, false).unwrap();
    assert_eq!(latest.versions, 1);
}

#[test]
fn an_object_of_the_oldest_form_is_refused() {
    let rig = Rig::new();
    rig.put("bucket/k/xl.json", b"{}");
    assert_eq!(commit(&rig, "k", version(0, 10)), Err(DriveError::OlderForm));
    rig.put("bucket/k/xl.meta", b"garbage");
    assert_eq!(commit(&rig, "k", version(0, 10)), Ok(None));
}

#[test]
fn a_record_that_vanishes_before_the_rename_is_named() {
    let rig = Rig::new();
    let staged = rig.path("none");
    let answer = rig.drive.publish(&staged, &rig.path("bucket/xl.meta"), &live());
    assert_eq!(answer, Err(DriveError::CommitRecordMissing));
}
