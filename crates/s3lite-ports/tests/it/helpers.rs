//! Value helpers, default methods and the `Display` of the trait objects.
use crate::common::*;
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::object::{BucketPrefix, ObjectRef, PartRef, UploadRef};
use s3lite_ports::ports::storage::{RenameMove, StorageAPI, StoragePath, VersionLoc};
use std::sync::Arc;

#[test]
fn address_structs_keep_the_fields_they_are_built_from() {
    let o = ObjectRef::new("bkt", "dir/obj");
    assert_eq!((o.bucket, o.object), ("bkt", "dir/obj"));
    let p = BucketPrefix::new("bkt", "dir/");
    assert_eq!((p.bucket, p.prefix), ("bkt", "dir/"));
    let u = UploadRef::new("bkt", "obj", "up-1");
    assert_eq!((u.bucket, u.object, u.uploadID), ("bkt", "obj", "up-1"));
    // the structs are Copy: using one twice must compile and agree
    let part = PartRef { upload: u, partID: 3 };
    let again = part;
    assert_eq!((part.upload.uploadID, part.partID), (again.upload.uploadID, again.partID));
}

#[test]
fn storage_paths_convert_from_any_string_like() {
    let p = StoragePath::new("vol", String::from("a/b"));
    assert_eq!((p.volume.as_str(), p.path.as_str()), ("vol", "a/b"));
    let d = StoragePath::default();
    assert!(d.volume.is_empty() && d.path.is_empty());
    let mv = RenameMove { src: StoragePath::new("v", "s"), dst: StoragePath::new("v", "d") };
    assert_eq!((mv.src.path.as_str(), mv.dst.path.as_str()), ("s", "d"));
    let loc = VersionLoc::default();
    assert!(loc.versionID.is_empty() && loc.origvolume.is_empty());
}

#[test]
fn a_storage_trait_object_displays_as_its_string() {
    let st: Arc<dyn StorageAPI> = Arc::new(FakeStorage::new("/mnt/disk1"));
    assert_eq!(format!("{}", &*st), "/mnt/disk1");
    assert_eq!(st.to_string(), "/mnt/disk1");
}

#[test]
fn the_by_concrete_type_hooks_default_to_not_that_type() {
    // Go type assertions `disk.(*xlStorageDiskIDCheck)` / `store.(iamStorageWatcher)`: a plain implementer answers None
    let st = Arc::new(FakeStorage::new("d"));
    assert!(st.as_any_arc().is_none());
    let iam = Arc::new(FakeIamStore::new());
    assert!(iam.as_watcher().is_none());
}

#[test]
fn the_fake_drive_behaves_like_a_drive_for_the_helpers_that_use_one() {
    let st = FakeStorage::new("d");
    assert_eq!(st.GetDiskID().unwrap(), "drive-1");
    st.SetDiskID("drive-2");
    assert_eq!(st.GetDiskID().unwrap(), "drive-2");
    assert_eq!(st.GetDiskLoc(), (0, 1, 2));
}
