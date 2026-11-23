//! Value helpers, default methods and the `Display` of the trait objects.
use crate::common::{FakeIamStore, FakeStorage};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::object::{BucketPrefix, ObjectRef, PartRef, UploadRef};
use s3lite_ports::ports::storage::{RenameMove, StorageAPI, StoragePath, VersionLoc};
use std::sync::Arc;

#[test]
fn address_structs_keep_the_fields_they_are_built_from() {
    let object_ref = ObjectRef::new("bkt", "dir/obj");
    assert_eq!((object_ref.bucket, object_ref.object), ("bkt", "dir/obj"));
    let bucket_prefix = BucketPrefix::new("bkt", "dir/");
    assert_eq!((bucket_prefix.bucket, bucket_prefix.prefix), ("bkt", "dir/"));
    let upload_ref = UploadRef::new("bkt", "obj", "up-1");
    assert_eq!((upload_ref.bucket, upload_ref.object, upload_ref.upload_id), ("bkt", "obj", "up-1"));
    // the structs are Copy: using one twice must compile and agree
    let part = PartRef { upload: upload_ref, part_id: 3 };
    let again = part;
    assert_eq!((part.upload.upload_id, part.part_id), (again.upload.upload_id, again.part_id));
}

#[test]
fn storage_paths_convert_from_any_string_like() {
    let storage_path = StoragePath::new("vol", String::from("a/b"));
    assert_eq!((storage_path.volume.as_str(), storage_path.path.as_str()), ("vol", "a/b"));
    let default_path = StoragePath::default();
    assert!(default_path.volume.is_empty() && default_path.path.is_empty());
    let mv = RenameMove { src: StoragePath::new("v", "s"), dst: StoragePath::new("v", "d") };
    assert_eq!((mv.src.path.as_str(), mv.dst.path.as_str()), ("s", "d"));
    let loc = VersionLoc::default();
    assert!(loc.version_id.is_empty() && loc.origvolume.is_empty());
}

#[test]
fn a_storage_trait_object_displays_as_its_string() {
    let state: Arc<dyn StorageAPI> = Arc::new(FakeStorage::new("/mnt/disk1"));
    assert_eq!(format!("{}", &*state), "/mnt/disk1");
    assert_eq!(state.to_string(), "/mnt/disk1");
}

#[test]
fn the_by_concrete_type_hooks_default_to_not_that_type() {
    // Go type assertions `disk.(*xlStorageDiskIDCheck)` / `store.(iamStorageWatcher)`: a plain implementer answers None
    let state = Arc::new(FakeStorage::new("d"));
    assert!(state.as_any_arc().is_none());
    let iam = Arc::new(FakeIamStore::new());
    assert!(iam.as_watcher().is_none());
}

#[test]
fn the_fake_drive_behaves_like_a_drive_for_the_helpers_that_use_one() {
    let state = FakeStorage::new("d");
    assert_eq!(state.get_disk_id().unwrap(), "drive-1");
    state.set_disk_id("drive-2");
    assert_eq!(state.get_disk_id().unwrap(), "drive-2");
    assert_eq!(state.get_disk_loc(), (0, 1, 2));
}

#[test]
fn a_drive_that_does_not_count_waiting_calls_has_none() {
    let state: Arc<dyn StorageAPI> = Arc::new(FakeStorage::new("d"));
    assert_eq!(state.waiting_calls(), 0);
}
