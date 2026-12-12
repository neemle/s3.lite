//! What is on the drive when a change of an object's metadata stops half way, as a crash does: the xl.meta that was
//! there stays whole until the new one takes its name, and the data of a removed version leaves the object only after
//! the metadata no longer names it.
use super::*;
use crate::host::OsCall;

/// A payload that keeps xl.meta above the size from which the drive writes it through `fdatasync`.
const BIG_INLINE: usize = 8192;

/// An open drive with the volume `photos`, and the plan of failures its host answers (empty).
async fn planned_drive(tag: &str) -> (Arc<XlStorage>, UnitDir, crate::host_faults_tests::FaultPlan) {
    let host = ConfigHost::new();
    let plan = host.plan.clone();
    let (storage, dir) = open_drive_with(tag, FORMAT, host);
    storage.make_vol(&Ctx::background(), "photos").await.unwrap();
    (storage, dir, plan)
}

async fn put_version(storage: &XlStorage, path: &str, info: FileInfo) {
    let target = MetaTarget { origvolume: "", volume: "photos", path };
    storage.write_metadata(&Ctx::background(), target, info).await.unwrap();
}

/// The object `path` with a version whose payload is in the data directory `DATA_A`.
async fn put_version_with_data(storage: &XlStorage, dir: &UnitDir, path: &str) -> FileInfo {
    let version = staged_upload("photos", path, VERSION_A, DATA_A);
    put_version(storage, path, version.clone()).await;
    std::fs::create_dir_all(dir.child(&format!("photos/{path}/{DATA_A}"))).unwrap();
    std::fs::write(dir.child(&format!("photos/{path}/{DATA_A}/part.1")), b"data!").unwrap();
    version
}

/// An object with that version and a second, large one stored inline.
async fn two_versions(storage: &XlStorage, dir: &UnitDir) -> FileInfo {
    let version = put_version_with_data(storage, dir, "obj").await;
    put_version(storage, "obj", inline_upload("photos", "obj", VERSION_B, &vec![7u8; BIG_INLINE])).await;
    version
}

fn meta_bytes(dir: &UnitDir) -> Vec<u8> {
    std::fs::read(dir.child("photos/obj/xl.meta")).unwrap()
}

fn has_payload(dir: &UnitDir) -> bool {
    holds(dir, &format!("photos/obj/{DATA_A}/part.1"))
}

/// A second name for the xl.meta that is there now: it shows whether that file was later written over in place.
fn keep_old_meta(dir: &UnitDir) -> (String, Vec<u8>) {
    let kept = dir.child("photos/old-meta");
    std::fs::hard_link(dir.child("photos/obj/xl.meta"), &kept).unwrap();
    (kept, meta_bytes(dir))
}

fn assert_replaced_whole(dir: &UnitDir, kept: (String, Vec<u8>)) {
    let (path, before) = kept;
    assert_ne!(meta_bytes(dir), before, "the metadata was changed");
    assert_eq!(std::fs::read(path).unwrap(), before, "the old xl.meta was written over in place: a crash truncates it");
}

#[tokio::test]
async fn a_bulk_version_delete_replaces_the_metadata_instead_of_writing_over_it() {
    let (storage, dir, _plan) = planned_drive("crash-bulk-replace").await;
    let version = two_versions(&storage, &dir).await;
    let kept = keep_old_meta(&dir);

    storage.delete_file_versions(&Ctx::background(), "photos", "obj", &[version]).await.unwrap();

    assert_replaced_whole(&dir, kept);
}

#[tokio::test]
async fn adding_a_version_replaces_the_metadata_instead_of_writing_over_it() {
    let (storage, dir, _plan) = planned_drive("crash-add-replace").await;
    put_version(&storage, "obj", inline_upload("photos", "obj", VERSION_A, b"first")).await;
    let kept = keep_old_meta(&dir);

    put_version(&storage, "obj", inline_upload("photos", "obj", VERSION_B, b"second")).await;

    assert_replaced_whole(&dir, kept);
}

#[tokio::test]
async fn cleaning_stale_inline_data_replaces_the_metadata_instead_of_writing_over_it() {
    let (storage, dir, _plan) = planned_drive("crash-clean-replace").await;
    std::fs::create_dir_all(dir.child("photos/obj")).unwrap();
    std::fs::write(dir.child("photos/obj/xl.meta"), meta_with_stale_inline(&storage, b"hello")).unwrap();
    let kept = keep_old_meta(&dir);

    storage.clean_abandoned_data(&Ctx::background(), "photos", "obj").await.unwrap();

    assert_replaced_whole(&dir, kept);
}

#[tokio::test]
async fn a_bulk_version_delete_that_cannot_flush_the_new_metadata_leaves_the_old_one_whole() {
    let (storage, dir, plan) = planned_drive("crash-bulk-flush").await;
    let version = two_versions(&storage, &dir).await;
    let before = meta_bytes(&dir);
    plan.fail(OsCall::Fdatasync, "", libc::EIO);

    storage.delete_file_versions(&Ctx::background(), "photos", "obj", &[version]).await.unwrap_err();

    assert_eq!(meta_bytes(&dir), before, "the metadata of the object is what it was before the failed delete");
}

#[tokio::test]
async fn a_bulk_version_delete_keeps_the_data_while_the_metadata_still_names_it() {
    let (storage, dir, plan) = planned_drive("crash-bulk-data").await;
    let version = two_versions(&storage, &dir).await;
    plan.fail(OsCall::Fdatasync, "", libc::EIO);

    storage.delete_file_versions(&Ctx::background(), "photos", "obj", &[version]).await.unwrap_err();

    assert!(has_payload(&dir), "the metadata was not replaced, so the data it names must still be there");
}

#[tokio::test]
async fn a_version_delete_keeps_the_data_while_the_metadata_still_names_it() {
    let (storage, dir, plan) = planned_drive("crash-one-data").await;
    let version = two_versions(&storage, &dir).await;
    plan.fail(OsCall::Fdatasync, "", libc::EIO);

    storage.delete_version(&Ctx::background(), delete_req("photos", "obj", version)).await.unwrap_err();

    assert!(has_payload(&dir), "the metadata was not replaced, so the data it names must still be there");
}

#[tokio::test]
async fn a_bulk_delete_of_the_last_version_keeps_the_data_until_the_metadata_is_gone() {
    let (storage, dir, plan) = planned_drive("crash-bulk-last").await;
    let version = put_version_with_data(&storage, &dir, "obj").await;
    plan.fail(OsCall::Rename, "photos/obj/xl.meta", libc::EIO);

    storage.delete_file_versions(&Ctx::background(), "photos", "obj", &[version]).await.unwrap_err();

    assert!(holds(&dir, "photos/obj/xl.meta") && has_payload(&dir), "the object is as whole as before");
}

#[tokio::test]
async fn a_delete_of_the_last_version_keeps_the_data_until_the_metadata_is_gone() {
    let (storage, dir, plan) = planned_drive("crash-one-last").await;
    let version = put_version_with_data(&storage, &dir, "obj").await;
    plan.fail(OsCall::Rename, "photos/obj/xl.meta", libc::EIO);

    storage.delete_version(&Ctx::background(), delete_req("photos", "obj", version)).await.unwrap_err();

    assert!(holds(&dir, "photos/obj/xl.meta") && has_payload(&dir), "the object is as whole as before");
}

#[tokio::test]
async fn a_bulk_delete_of_the_last_version_with_data_removes_the_object_and_its_empty_parents() {
    let (storage, dir, _plan) = planned_drive("crash-bulk-prune").await;
    let version = put_version_with_data(&storage, &dir, "a/b/obj").await;

    storage.delete_file_versions(&Ctx::background(), "photos", "a/b/obj", &[version]).await.unwrap();

    assert!(!holds(&dir, "photos/a") && holds(&dir, "photos"), "nothing of the object is left, the volume stays");
}

#[tokio::test]
async fn a_delete_of_the_last_version_with_data_removes_the_object_and_its_empty_parents() {
    let (storage, dir, _plan) = planned_drive("crash-one-prune").await;
    let version = put_version_with_data(&storage, &dir, "a/b/obj").await;

    storage.delete_version(&Ctx::background(), delete_req("photos", "a/b/obj", version)).await.unwrap();

    assert!(!holds(&dir, "photos/a") && holds(&dir, "photos"), "nothing of the object is left, the volume stays");
}

/// Fails the move of the data directory of the version to the trash, after the metadata has stopped naming it.
fn fail_data_move(plan: &crate::host_faults_tests::FaultPlan) {
    plan.fail(OsCall::Rename, &format!("photos/obj/{DATA_A}"), libc::EIO);
}

#[tokio::test]
async fn a_bulk_delete_is_done_once_the_metadata_is_gone_even_if_the_data_cannot_be_moved() {
    let (storage, dir, plan) = planned_drive("crash-bulk-left").await;
    let version = put_version_with_data(&storage, &dir, "obj").await;
    fail_data_move(&plan);

    let deleted = storage.delete_file_versions(&Ctx::background(), "photos", "obj", &[version]).await;

    assert!(!holds(&dir, "photos/obj/xl.meta") && has_payload(&dir), "the state a crash at this point leaves");
    deleted.unwrap();
}

#[tokio::test]
async fn a_delete_is_done_once_the_metadata_is_gone_even_if_the_data_cannot_be_moved() {
    let (storage, dir, plan) = planned_drive("crash-one-left").await;
    let version = put_version_with_data(&storage, &dir, "obj").await;
    fail_data_move(&plan);

    let deleted = storage.delete_version(&Ctx::background(), delete_req("photos", "obj", version)).await;

    assert!(!holds(&dir, "photos/obj/xl.meta") && has_payload(&dir), "the state a crash at this point leaves");
    deleted.unwrap();
}

#[tokio::test]
async fn a_version_delete_is_done_once_the_metadata_is_replaced_even_if_the_data_cannot_be_moved() {
    let (storage, dir, plan) = planned_drive("crash-one-kept-left").await;
    let version = two_versions(&storage, &dir).await;
    let before = meta_bytes(&dir);
    fail_data_move(&plan);

    let deleted = storage.delete_version(&Ctx::background(), delete_req("photos", "obj", version)).await;

    assert!(meta_bytes(&dir) != before && has_payload(&dir), "the version is out of the metadata, its data is left");
    deleted.unwrap();
}

#[tokio::test]
async fn the_forced_delete_that_a_bucket_delete_asks_of_the_drive_takes_left_over_data_with_it() {
    let (storage, dir, plan) = planned_drive("crash-bucket-left").await;
    let version = put_version_with_data(&storage, &dir, "obj").await;
    fail_data_move(&plan);
    let _ = storage.delete_version(&Ctx::background(), delete_req("photos", "obj", version)).await;
    plan.heal();

    storage.delete_vol(&Ctx::background(), "photos", true).await.unwrap();

    assert!(!holds(&dir, "photos"));
}
