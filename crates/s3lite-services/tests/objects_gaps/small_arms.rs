//! Small arms of the object layer of one set: a delete of all versions that a set does not do, a bulk delete over a set that lost
//! a drive, and a bulk delete of names that are not there.
use crate::drive_set::DriveSet;
use crate::prelude::*;
use s3lite_types::reloc::usage::{ObjectToDelete, ObjectV};

fn item(name: &str, version_id: &str) -> ObjectToDelete {
    ObjectToDelete { object_v: ObjectV { object_name: name.to_string(), version_id: version_id.to_string() }, ..Default::default() }
}

const BUCKET: &str = "bkt";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_set_does_not_delete_all_versions_of_an_object() {
    let set = DriveSet::start("sa-delete-all").await;
    set.put(BUCKET, "obj", b"data").await.expect("object");
    let refused = set.set.delete_object(BUCKET, "obj", ObjectOptions { delete_all_versions: true, ..Default::default() }).await;
    assert!(refused.is_err(), "{refused:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bulk_delete_of_a_set_that_lost_a_drive_still_deletes_and_names_what_is_absent() {
    let set = DriveSet::start("sa-bulk-vanished").await;
    set.put(BUCKET, "one", b"data").await.expect("object");
    set.put(BUCKET, "two", b"data").await.expect("object");
    set.vanish(0);
    let items = vec![item("one", ""), item("ghost", ""), item("two", "6b9f2c1e-7a53-4f0e-9a41-0d2c3b4a5f60")];
    let (deleted, errors) = set.set.delete_objects(BUCKET, &items, ObjectOptions { versioned: true, ..Default::default() }).await;
    assert_eq!((deleted.len(), errors.len()), (3, 3));
    let (_, errors) = set.set.delete_objects(BUCKET, &items, ObjectOptions::default()).await;
    assert_eq!(errors.len(), 3);
}
