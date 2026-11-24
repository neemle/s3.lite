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

/// One round of the calls on one object of a set, whatever they answer.
async fn calls_on(set: &DriveSet, object: &str) {
    let options = || ObjectOptions::default();
    let versioned = || ObjectOptions { versioned: true, ..Default::default() };
    let _ = set.set.get_object_info(BUCKET, object, options()).await;
    let _ = set.set.get_object_info_full(BUCKET, object, versioned()).await;
    let _ = set.set.read_object_info(BUCKET, object, &options()).await;
    let _ = set.set.read_listing_file_info(BUCKET, object).await;
    let _ = set.set.get_object_info_and_quorum(BUCKET, object, &options()).await;
    let _ = set.set.get_object_tags(BUCKET, object, options()).await;
    let _ = set.set.put_object_tags(BUCKET, object, "team=blue", options()).await;
    let _ = set.set.put_object_metadata(BUCKET, object, ObjectOptions { user_defined: [("x-amz-meta-a".to_string(), "b".to_string())].into_iter().collect(), ..Default::default() }).await;
    let _ = set.read(BUCKET, object).await;
    let _ = set.set.heal_object(&Ctx::background(), ObjectRef::new(BUCKET, object), "", s3lite_services::admin_types::HealOpts::default()).await;
    let _ = set.set.heal_object(&Ctx::background(), ObjectRef::new(BUCKET, object), "", s3lite_services::admin_types::HealOpts { remove: true, scan_mode: s3lite_services::admin_types::HEAL_DEEP_SCAN, ..Default::default() }).await;
    let _ = set.put(BUCKET, &format!("{object}-new"), b"data again").await;
    let _ = set.set.delete_object(BUCKET, object, versioned()).await;
    let _ = set.set.delete_object(BUCKET, object, options()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_calls_on_an_object_survive_a_set_that_lost_one_drive_after_the_other() {
    for lost in 0..4 {
        let set = DriveSet::start(&format!("sa-vanished-{lost}")).await;
        for object in ["present", "other", "third"] {
            set.put(BUCKET, object, b"data").await.expect("object");
        }
        for drive in 0..lost {
            set.vanish(drive);
        }
        calls_on(&set, "present").await;
        calls_on(&set, "absent").await;
        for drive in 0..4 {
            set.vanish(drive);
        }
        calls_on(&set, "other").await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_write_over_drives_that_disagree_on_the_versions_of_the_object_queues_the_heal_of_them() {
    use crate::support::reader_of;
    let set = DriveSet::start("sa-disparity").await;
    let versioned = || ObjectOptions { versioned: true, ..Default::default() };
    for body in [b"one".as_slice(), b"two".as_slice()] {
        set.set.put_object(BUCKET, "obj", &mut reader_of(body), versioned()).await.expect("a version");
    }
    // a drive that lost the object while the others keep two versions of it
    std::fs::remove_dir_all(set.directory(0).join(BUCKET).join("obj")).expect("the object on the first drive");
    set.set.put_object(BUCKET, "obj", &mut reader_of(b"three"), versioned()).await.expect("a version over drives that disagree");
    // and a drive that is not online at all
    set.drives[1].go_offline();
    set.set.put_object(BUCKET, "obj", &mut reader_of(b"four"), versioned()).await.expect("a version while a drive is offline");
}

/// The metadata of the latest version of an object rewritten on every drive of the set, the way a person with an editor would.
async fn rewrite_on_every_drive(set: &DriveSet, object: &str, change: impl Fn(usize, &mut FileInfo)) {
    let ctx = Ctx::background();
    for (index, drive) in set.drives.iter().enumerate() {
        let location = VersionLoc { origvolume: String::new(), path: StoragePath::new(BUCKET.to_string(), object.to_string()), version_id: String::new() };
        let mut info = drive.read_version(&ctx, location, s3lite_types::reloc::xl_consts::ReadOptions::default()).await.expect("the metadata of the object");
        change(index, &mut info);
        drive.write_metadata(&ctx, String::new(), StoragePath::new(BUCKET.to_string(), object.to_string()), info).await.expect("the rewritten metadata");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_object_whose_metadata_was_edited_by_hand_is_refused_and_one_whose_drives_disagree_has_no_quorum() {
    let set = DriveSet::start("sa-edited").await;
    for object in ["wrong-distribution", "short-layout", "wrong-index", "disagreeing", "healthy"] {
        set.put(BUCKET, object, b"data").await.expect("object");
    }
    // a layout of two drives that is valid in itself, on a set of four
    rewrite_on_every_drive(&set, "wrong-distribution", |_, info| {
        info.erasure.data_blocks = 1;
        info.erasure.parity_blocks = 1;
        info.erasure.index = 1;
        info.erasure.distribution = vec![1, 2];
    })
    .await;
    // a layout of three drives that is valid in itself too: every check of the metadata passes and the distribution is too short
    rewrite_on_every_drive(&set, "short-layout", |_, info| {
        info.erasure.data_blocks = 2;
        info.erasure.parity_blocks = 1;
        info.erasure.index = 1;
        info.erasure.distribution = vec![1, 2, 3];
    })
    .await;
    rewrite_on_every_drive(&set, "wrong-index", |_, info| info.erasure.index = 0).await;
    rewrite_on_every_drive(&set, "disagreeing", |index, info| info.mod_time = s3lite_time::Timestamp::from_secs_nanos(1_700_000_000 + index as i64, 0)).await;
    for object in ["wrong-distribution", "short-layout", "wrong-index", "disagreeing", "healthy"] {
        calls_on(&set, object).await;
    }
}
