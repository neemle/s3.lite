use super::fakes::{marker, object, version};
use super::records::{data, data_dir, old_form, read, remove};
use super::support::{Rig, at, live};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{DriveError, Version};

#[test]
fn an_update_changes_a_version_that_exists() {
    let rig = Rig::new();
    rig.write_inline("k", version(1, 10), Some(b"inline"));
    let changed = version(1, 10);
    rig.forget_log();
    rig.drive.update_version(at("k"), changed.clone(), false, &live()).unwrap();
    assert!(!rig.logged().iter().any(|call| call.starts_with("sync ")));
    rig.drive.update_version(at("k"), changed.clone(), true, &live()).unwrap();
    assert_eq!(read(&rig, "k", 1), Ok(changed));
    let other = rig.drive.update_version(at("k"), version(2, 10), true, &live());
    assert_eq!(other, Err(DriveError::VersionNotFound));
    let none = rig.drive.update_version(at("n"), version(2, 10), true, &live());
    assert_eq!(none, Err(DriveError::VersionNotFound));
}

#[test]
fn an_update_without_metadata_is_refused() {
    let rig = Rig::new();
    let mut bare = object(1, 10, 10);
    bare.system = None;
    bare.user = None;
    let mut silent = marker(1, 10);
    silent.system = None;
    let refused = [
        Version::Object(Box::new(bare)),
        Version::DeleteMarker(silent),
        old_form(1, b"legacy"),
    ];
    for version in refused {
        let answer = rig.drive.update_version(at("k"), version, true, &live());
        assert_eq!(answer, Err(DriveError::InvalidArgument));
    }
}

#[test]
fn a_marker_and_the_oldest_form_are_not_updated() {
    let rig = Rig::new();
    let mut gone = marker(2, 10);
    gone.system = Some(Vec::new());
    rig.write("k", Version::DeleteMarker(gone.clone()));
    let update = Version::DeleteMarker(gone);
    let marked = rig.drive.update_version(at("k"), update, true, &live());
    assert_eq!(marked, Err(DriveError::MethodNotAllowed));
    rig.write("old", old_form(1, b"legacy"));
    let over = rig.drive.update_version(at("old"), version(1, 10), true, &live());
    assert_eq!(over, Err(DriveError::MethodNotAllowed));
}

#[test]
fn unreferenced_data_and_inline_entries_are_removed() {
    let rig = Rig::new();
    rig.write_inline("k", version(1, 10), Some(b"inline"));
    let kept = data_dir(&rig, "k", 1);
    let orphan = data_dir(&rig, "k", 9);
    rig.put("bucket/k/DD-upper/part.1", b"x");
    rig.put("bucket/k/legacy/part.1", b"x");
    rig.drive.remove_unreferenced(at("k"), &live()).unwrap();
    assert!(rig.exists(&kept) && rig.exists("bucket/k/legacy"));
    assert!(!rig.exists(&orphan) && !rig.exists("bucket/k/DD-upper"));
    assert_eq!(data(&rig, "k").as_deref(), Some(&b"12345"[..]));
    let none = rig.drive.remove_unreferenced(at("n"), &live());
    assert_eq!(none, Err(DriveError::FileNotFound));
}

#[test]
fn a_converted_data_directory_is_removed_by_its_name() {
    let rig = Rig::new();
    let names = [("k", &b"legacy"[..]), ("odd", b"../x"), ("dot", b"a.b"), ("none", b""), ("raw", b"\xff")];
    for (key, name) in names {
        rig.write(key, old_form(0, name));
        rig.put(&format!("bucket/{key}/legacy/part.1"), b"x");
        rig.drive.delete_version(at(key), remove(0), &live()).unwrap();
    }
    assert!(!rig.exists("bucket/k"));
    for key in ["odd", "dot", "none", "raw"] {
        assert!(rig.exists(&format!("bucket/{key}/legacy")));
    }
}
