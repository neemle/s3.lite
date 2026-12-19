use super::fakes::{SYSTEM, data_dir_name, marker, moved_version, object, version};
use super::support::{Rig, abandoned, at, live};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{
    Deletion, DriveError, LegacyObject, LegacyVersion, Location, NewVersion, Version, VersionId,
};

pub fn id(byte: u8) -> VersionId {
    VersionId([byte; 16])
}

pub fn remove(byte: u8) -> Deletion {
    Deletion::Remove {
        id: id(byte),
        restore: None,
        free_version: Some(id(77)),
    }
}

pub fn mark(byte: u8, create: bool) -> Deletion {
    Deletion::Mark {
        marker: marker(byte, 50),
        create,
        free_version: None,
    }
}

pub fn read(rig: &Rig, key: &str, byte: u8) -> Result<Version, DriveError> {
    rig.drive.read_version(at(key), Some(id(byte)), false).map(|read| read.version)
}

pub fn data(rig: &Rig, key: &str) -> Option<Vec<u8>> {
    rig.drive.read_version(at(key), None, true).unwrap().data
}

pub fn data_dir(rig: &Rig, key: &str, byte: u8) -> String {
    let directory = format!("bucket/{key}/{}", data_dir_name(byte.wrapping_add(100)));
    rig.put(&format!("{directory}/part.1"), b"12345");
    directory
}

fn new_version(byte: u8, first: bool) -> NewVersion {
    NewVersion {
        version: version(byte, 10),
        inline: None,
        first,
    }
}

#[test]
fn versions_are_read_newest_first() {
    let rig = Rig::new();
    rig.write("k", version(1, 10));
    rig.write("k", version(2, 20));
    let latest = rig.drive.read_version(at("k"), None, false).unwrap();
    assert_eq!((latest.version.id(), latest.latest, latest.versions), (id(2), true, 2));
    assert_eq!(latest.successor_modified_ns, None);
    let older = rig.drive.read_version(at("k"), Some(id(1)), false).unwrap();
    assert_eq!((older.latest, older.successor_modified_ns), (false, Some(20)));
    assert_eq!(read(&rig, "k", 3), Err(DriveError::VersionNotFound));
}

#[test]
fn a_missing_record_answers_by_what_was_asked() {
    let rig = Rig::new();
    let latest = rig.drive.read_version(at("k"), None, false);
    assert_eq!(latest.err(), Some(DriveError::FileNotFound));
    assert_eq!(read(&rig, "k", 1), Err(DriveError::VersionNotFound));
    rig.put("bucket/k/xl.meta", b"");
    assert_eq!(rig.drive.read_record(at("k"), true), Err(DriveError::FileNotFound));
    rig.put("bucket/k/xl.meta", b"garbage");
    assert_eq!(read(&rig, "k", 1), Err(DriveError::FileCorrupt));
    assert_eq!(rig.drive.read_record(at("k"), false).unwrap(), b"garbage");
}

#[test]
fn a_record_is_given_without_inline_data_unless_asked() {
    let rig = Rig::new();
    rig.write_inline("k", version(1, 10), Some(b"shard"));
    let whole = rig.drive.read_record(at("k"), true).unwrap();
    let bare = rig.drive.read_record(at("k"), false).unwrap();
    assert_ne!(whole, bare);
    rig.write("plain", version(1, 10));
    let stored = rig.drive.read_record(at("plain"), true).unwrap();
    assert_eq!(rig.drive.read_record(at("plain"), false).unwrap(), stored);
}

#[test]
fn small_data_comes_with_the_version_and_a_part_file_wins() {
    let rig = Rig::new();
    rig.write_inline("k", version(1, 10), Some(b"inline"));
    assert_eq!(data(&rig, "k").as_deref(), Some(&b"inline"[..]));
    data_dir(&rig, "k", 1);
    assert_eq!(data(&rig, "k").as_deref(), Some(&b"12345"[..]));
    rig.write("large", Version::Object(Box::new(object(1, 10, 1 << 20))));
    data_dir(&rig, "large", 1);
    assert_eq!(data(&rig, "large"), None);
    rig.write("moved", moved_version(1, 10));
    data_dir(&rig, "moved", 1);
    assert_eq!(data(&rig, "moved"), None);
    rig.write("gone", Version::DeleteMarker(marker(1, 10)));
    assert_eq!(data(&rig, "gone"), None);
}

#[test]
fn parts_that_do_not_fit_bring_no_data() {
    let rig = Rig::new();
    let mut two = object(1, 10, 10);
    two.parts.numbers = vec![1, 2];
    rig.write("two", Version::Object(Box::new(two)));
    assert_eq!(data(&rig, "two"), None);
    let mut negative = object(1, 10, 10);
    negative.parts.numbers = vec![-1];
    rig.write("negative", Version::Object(Box::new(negative)));
    let answer = rig.drive.read_version(at("negative"), None, true);
    assert_eq!(answer.err(), Some(DriveError::FileCorrupt));
}

#[test]
fn a_free_version_is_not_the_latest() {
    let rig = Rig::new();
    rig.write("k", moved_version(1, 10));
    rig.drive.delete_version(at("k"), remove(1), &live()).unwrap();
    assert!(rig.exists("bucket/k/xl.meta"));
    let latest = rig.drive.read_version(at("k"), None, false);
    assert_eq!(latest.err(), Some(DriveError::FileNotFound));
}

#[test]
fn a_first_record_is_written_in_place() {
    let rig = Rig::new();
    rig.forget_log();
    rig.drive.write_version(at("k"), new_version(1, true), &live()).unwrap();
    let calls = rig.logged();
    assert!(!calls.iter().any(|call| call.starts_with("rename ") || call.starts_with("sync ")));
    let answer = rig.drive.write_version(at("other"), new_version(1, true), &abandoned());
    assert_eq!(answer, Err(DriveError::Canceled));
    assert!(!rig.exists("bucket/other/xl.meta"));
}

#[test]
fn the_first_record_of_a_multipart_upload_is_flushed() {
    let rig = Rig::new();
    let volume = format!("{SYSTEM}/multipart");
    let upload = Location::new(&volume, "h/u");
    rig.forget_log();
    rig.drive.write_version(upload, new_version(1, true), &live()).unwrap();
    assert!(rig.logged().iter().any(|call| call.starts_with("sync ")));
}

#[test]
fn an_abandoned_write_leaves_the_old_record() {
    let rig = Rig::new();
    rig.write("k", version(1, 10));
    let answer = rig.drive.write_version(at("k"), new_version(2, false), &abandoned());
    assert_eq!(answer, Err(DriveError::Canceled));
    assert_eq!(read(&rig, "k", 2), Err(DriveError::VersionNotFound));
    assert_eq!(rig.entries(&format!("{SYSTEM}/tmp")), 1);
}

#[test]
fn a_damaged_record_is_replaced() {
    let rig = Rig::new();
    rig.put("bucket/k/xl.meta", b"garbage");
    rig.write("k", version(1, 10));
    assert!(read(&rig, "k", 1).is_ok());
}


pub fn old_form(byte: u8, directory: &[u8]) -> Version {
    let old = LegacyVersion {
        id: id(byte),
        modified_ns: 5,
        object: LegacyObject {
            data_dir: directory.to_vec(),
            ..LegacyObject::default()
        },
        body: Vec::new(),
    };
    Version::Legacy(Box::new(old))
}
