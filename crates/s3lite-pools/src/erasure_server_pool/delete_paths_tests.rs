//! The delete of a name that more than one pool holds, and the failures that end a delete or a copy plan: the older copy
//! that is retired before the latest one, the pools that cannot take a marker, the lookup that cannot read, the movement
//! that has nowhere to go and the copy whose source is gone.
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_errs::PoolErrs;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use std::sync::Arc;

const BODY: &[u8] = b"the bytes a client wrote";
const V_ABSENT: &str = "11111111-1111-4111-8111-111111111111";

fn at(secs: i64) -> s3lite_time::Timestamp {
    s3lite_time::Timestamp::from_secs_nanos(secs, 0)
}

async fn write_into_pool(pools: &ErasureServerPools, pool: usize, secs: i64, versioned: bool) -> ObjectInfo {
    let mut body = body_of(BODY);
    let options = ObjectOptions { m_time: at(secs), versioned, ..Default::default() };
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.unwrap()
}

fn holds(drives: &[Arc<TestDrive>], pool: usize) -> bool {
    drives[pool * 4..pool * 4 + 4].iter().any(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT))
}

fn holder(index: usize) -> PoolErrs {
    PoolErrs { index, err: None }
}

fn failed(index: usize, error: Error) -> PoolErrs {
    PoolErrs { index, err: Some(s3lite_errkit::Shared::new(error)) }
}

fn quorum_lost(type_: RQErrType) -> Error {
    InsufficientReadQuorum { type_, ..Default::default() }.into()
}

async fn delete_from(pools: &ErasureServerPools, copies: &[PoolErrs]) -> Result<ObjectInfo> {
    pools.delete_object_from_all_pools(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), Default::default(), copies).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_a_name_two_pools_hold_retires_the_older_copy_and_then_the_latest_one() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, 1_700_000_000, false).await;
    write_into_pool(&pools, 1, 1_700_000_100, false).await;

    let deleted = ErasureServerPools::delete_object(&pools, &Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.expect("both copies are deleted");

    assert_eq!(deleted.name, WRITABLE_OBJECT);
    assert!(!holds(&drives, 0) && !holds(&drives, 1), "no pool keeps a copy of the name");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_older_copy_that_cannot_be_deleted_keeps_the_latest_copy_in_place() {
    let (pools, drives) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 0 {
            drive.delete_failures.lock().push_back(StorageError::FaultyDisk);
        }
    });
    write_into_pool(&pools, 0, 1_700_000_000, false).await;
    write_into_pool(&pools, 1, 1_700_000_100, false).await;

    let failure = ErasureServerPools::delete_object(&pools, &Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.expect_err("the older copy refuses to go");

    assert!(!is_err_object_not_found(&failure), "{failure:#}");
    assert!(holds(&drives, 1), "the latest copy is still served instead of an older write of the name");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_older_copy_that_is_already_gone_does_not_stop_the_delete_of_the_latest_one() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 1, 1_700_000_100, false).await;

    let deleted = delete_from(&pools, &[holder(1), holder(0)]).await.expect("the pool that holds nothing has nothing to refuse");

    assert_eq!(deleted.name, WRITABLE_OBJECT);
    assert!(!holds(&drives, 1), "the latest copy is deleted");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_older_pool_that_does_not_hold_the_named_version_does_not_stop_the_delete_of_the_latest_copy() {
    let (pools, drives) = writable_pools(2, 4);
    let written = write_into_pool(&pools, 1, 1_700_000_100, true).await;
    let options = ObjectOptions { version_id: written.version_id.clone(), versioned: true, ..Default::default() };

    let deleted = pools.delete_object_from_all_pools(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), options, &[holder(1), holder(0)]).await.expect("the pool that lacks the version has nothing to refuse");

    assert_eq!(deleted.name, WRITABLE_OBJECT);
    assert!(!holds(&drives, 1), "the version is purged from the pool that holds it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_that_lost_its_read_quorum_for_good_refuses_the_delete_before_any_copy_goes() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, 1_700_000_000, false).await;
    write_into_pool(&pools, 1, 1_700_000_100, false).await;

    let failure = delete_from(&pools, &[holder(1), failed(0, quorum_lost(RQ_INSUFFICIENT_ONLINE_DRIVES))]).await.expect_err("the pool cannot be trusted to hold the name");

    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&failure).is_some(), "{failure:#}");
    assert!(holds(&drives, 0) && holds(&drives, 1), "nothing was deleted");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_whose_copies_disagree_or_that_failed_otherwise_is_still_deleted_from() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, 1_700_000_000, false).await;
    write_into_pool(&pools, 1, 1_700_000_100, false).await;

    let deleted = delete_from(&pools, &[holder(1), failed(0, quorum_lost(RQ_INCONSISTENT_META))]).await.expect("an inconsistent copy is deleted like any other");
    assert_eq!(deleted.name, WRITABLE_OBJECT);
    assert!(!holds(&drives, 0) && !holds(&drives, 1));

    write_into_pool(&pools, 0, 1_700_000_200, false).await;
    delete_from(&pools, &[failed(0, StorageError::DiskNotFound.into())]).await.expect("a pool that failed for another reason is still asked to delete");
    assert!(!holds(&drives, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_of_a_name_that_no_pool_holds_cannot_be_planned() {
    let (pools, _) = writable_pools(2, 4);
    let spec = |src_info: ObjectInfo, src_opts: ObjectOptions, dst_opts: ObjectOptions| CopySpec { src_bucket: WRITABLE_BUCKET, src_object: "archive/gone.jpg", dst_bucket: WRITABLE_BUCKET, dst_object: "archive/gone.jpg", src_info, src_opts, dst_opts };
    let metadata_only = ObjectInfo { metadata_only: true, ..Default::default() };

    let in_place = ErasureServerPools::prepare_copy_object(&pools, &Ctx::background(), &spec(metadata_only.clone(), Default::default(), Default::default())).await.expect_err("the update of a name that is not there");
    let as_new_version = ErasureServerPools::prepare_copy_object(&pools, &Ctx::background(), &spec(metadata_only, Default::default(), ObjectOptions { versioned: true, version_id: V_ABSENT.to_string(), ..Default::default() })).await.expect_err("the new version of a name that is not there");

    assert!(is_err_object_not_found(&in_place), "{in_place:#}");
    assert!(is_err_object_not_found(&as_new_version), "{as_new_version:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_copies_of_a_name_a_marker_hides_are_not_copied_over_drives_that_cannot_delete_them() {
    let (pools, drives) = writable_pools(1, 4);
    let written = write_into_pool(&pools, 0, 1_700_000_000, true).await;
    let marker = ErasureServerPools::delete_object(&pools, &Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { versioned: true, ..Default::default() }).await.unwrap();
    for drive in &drives[..3] {
        drive.go_offline();
    }

    let marker_hides_it = pools.copy_without_delete_quorum(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &marker.version_id).await;
    let version_is_there = pools.copy_without_delete_quorum(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &written.version_id).await;

    assert!(marker_hides_it, "the addressed version is a marker: a copy exists that the pool cannot delete");
    assert!(version_is_there, "the addressed version is readable");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_no_pool_can_take_is_refused_with_the_failure_of_the_first_pool() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, 1_700_000_000, true).await;
    write_into_pool(&pools, 1, 1_700_000_100, true).await;
    for drive in &drives {
        drive.go_offline();
    }

    let failure = ErasureServerPools::delete_object(&pools, &Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { versioned: true, ..Default::default() }).await.expect_err("no pool has the quorum to write the marker");

    assert!(!is_err_object_not_found(&failure), "{failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_a_name_no_pool_can_read_is_refused_as_a_write_quorum_loss() {
    let (pools, _) = configured_writable_pools(2, 4, |_, disk, drive| {
        if disk >= 1 {
            drive.raw_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskNotFound));
            drive.version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskNotFound));
        }
    });
    write_into_pool(&pools, 1, 1_700_000_100, false).await;

    let failure = ErasureServerPools::delete_object(&pools, &Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.expect_err("the first pool cannot say whether it holds the name");

    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&failure).is_some(), "{failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_that_replaces_a_version_the_drives_cannot_read_is_refused_with_their_failure() {
    let (pools, _) = configured_writable_pools(2, 4, |_, disk, drive| {
        if disk >= 2 {
            drive.version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskNotFound));
        }
    });
    let options = ObjectOptions { versioned: true, version_id: V_ABSENT.to_string(), delete_marker: true, refuse_locked_overwrite: true, ..Default::default() };

    let failure = ErasureServerPools::delete_object(&pools, &Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options).await.expect_err("the version cannot be read, so the lock cannot be judged");

    assert!(!is_err_object_not_found(&failure), "{failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_movement_delete_of_a_marker_that_no_pool_has_room_for_is_refused() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, drive| {
        drive.total_space = 0;
        drive.free_space = 0;
    });
    let options = ObjectOptions { data_movement: true, src_pool_idx: 0, delete_marker: true, versioned: true, m_time: at(1_700_000_000), version_id: V_ABSENT.to_string(), ..Default::default() };

    let failure = ErasureServerPools::delete_object(&pools, &Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options).await.expect_err("the marker has no pool to move to");

    assert!(s3lite_errkit::find::<_, StorageFull>(&failure).is_some() || is_err_object_not_found(&failure) || is_err_version_not_found(&failure), "{failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_latest_copy_that_cannot_be_deleted_fails_the_delete_after_the_older_copy_went() {
    let (pools, drives) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 1 {
            drive.delete_failures.lock().push_back(StorageError::FaultyDisk);
        }
    });
    write_into_pool(&pools, 0, 1_700_000_000, false).await;
    write_into_pool(&pools, 1, 1_700_000_100, false).await;

    let failure = ErasureServerPools::delete_object(&pools, &Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.expect_err("the latest copy refuses to go");

    assert!(!is_err_object_not_found(&failure), "{failure:#}");
    assert!(!holds(&drives, 0), "the older copy was retired first");
    assert!(holds(&drives, 1), "the latest copy is still served");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_plan_to_a_bucket_name_no_bucket_has_is_refused_and_so_is_one_that_no_pool_has_room_for() {
    let (pools, _) = writable_pools(2, 4);
    let spec = |dst_bucket: &'static str| CopySpec { src_bucket: WRITABLE_BUCKET, src_object: "archive/src.jpg", dst_bucket, dst_object: "archive/dst.jpg", src_info: ObjectInfo { size: 10, ..Default::default() }, src_opts: Default::default(), dst_opts: Default::default() };

    let bad_bucket = ErasureServerPools::prepare_copy_object(&pools, &Ctx::background(), &spec("x")).await.err().expect("a bucket name of one letter");
    assert!(s3lite_errkit::find::<_, s3lite_types::cmd::BucketNameInvalid>(&bad_bucket).is_some(), "{bad_bucket:#}");

    let (full, _) = configured_writable_pools(2, 4, |_, _, drive| {
        drive.total_space = 0;
        drive.free_space = 0;
    });
    let no_room = ErasureServerPools::prepare_copy_object(&full, &Ctx::background(), &spec(WRITABLE_BUCKET)).await.err().expect("no pool takes a new name");
    assert!(s3lite_errkit::find::<_, StorageFull>(&no_room).is_some(), "{no_room:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_of_a_name_whose_pool_can_still_read_it_but_not_delete_it_is_not_made() {
    let (pools, drives) = writable_pools(1, 4);
    let written = write_into_pool(&pools, 0, 1_700_000_000, true).await;
    let marker = ErasureServerPools::delete_object(&pools, &Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { versioned: true, ..Default::default() }).await.unwrap();
    for drive in &drives[..2] {
        drive.go_offline();
    }

    let marker_hides_it = pools.copy_without_delete_quorum(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &marker.version_id).await;
    let version_is_there = pools.copy_without_delete_quorum(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &written.version_id).await;

    assert!(marker_hides_it, "the pool reads the marker, which is a copy it cannot delete");
    assert!(version_is_there, "the pool reads the version, which is a copy it cannot delete");
}
