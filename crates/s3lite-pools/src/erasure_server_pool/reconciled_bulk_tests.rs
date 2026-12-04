//! The bulk delete of a node with more than one pool: what it answers for a name that is tiered, for a name no pool
//! holds, for a pool that cannot say what it holds, and for the pools that fail one name together.
use super::bulk_delete_tests::*;
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool::tier_fixture_tests::*;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use std::sync::Arc;

/// The options of a bulk delete that deletes data: every name of the request is physically removed.
fn plain() -> ObjectOptions {
    ObjectOptions::default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tiered_name_of_a_bulk_request_is_deleted_by_the_reconciled_delete_beside_the_names_the_pools_delete_in_bulk() {
    let (pools, _) = writable_pools(2, 4);
    install_tier_services(&pools);
    let tiered = write(&pools, "tiered.txt", FIRST, plain()).await;
    tier_a_version(&pools, WRITABLE_BUCKET, "tiered.txt", &tiered).await;
    write(&pools, "plain.txt", SECOND, plain()).await;

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[("plain.txt", ""), ("tiered.txt", "")], plain()).await;

    assert!(errs.iter().all(Option::is_none), "both names were deleted: {errs:?}");
    assert_eq!(deleted[0].object_name, "plain.txt");
    assert!(deleted[0].found);
    assert_eq!(deleted[1].object_name, "tiered.txt", "the answers keep the order of the request");
    assert!(deleted[1].found, "the delete of the tiered name is reported as found");
    assert!(is_err_object_not_found(&read_failure(&pools, "tiered.txt", plain()).await), "the tiered name is gone");
    assert!(is_err_object_not_found(&read_failure(&pools, "plain.txt", plain()).await), "the plain name is gone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tiered_version_is_deleted_as_the_prefix_of_its_name_decides_whether_the_bucket_is_versioned() {
    let (pools, _) = writable_pools(2, 4);
    install_tier_services(&pools);
    let tiered = write(&pools, "keep/tiered.txt", FIRST, versioned()).await;
    tier_a_version(&pools, WRITABLE_BUCKET, "keep/tiered.txt", &tiered).await;
    let options = ObjectOptions { prefix_enabled_fn: Some(Arc::new(|name: &str| name.starts_with("keep/"))), ..Default::default() };

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[("keep/tiered.txt", &tiered.version_id)], options).await;

    assert!(errs[0].is_none(), "{errs:?}");
    assert!(deleted[0].found);
    let gone = read_failure(&pools, "keep/tiered.txt", ObjectOptions { versioned: true, version_id: tiered.version_id.clone(), ..Default::default() }).await;
    assert!(is_err_version_not_found(&gone), "the version the request named is gone: {gone:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tiered_version_that_the_lifecycle_expires_is_deleted_with_the_protection_it_was_approved_with() {
    let (pools, _) = writable_pools(2, 4);
    noncurrent_versions_expire_after_a_day(&pools);
    install_tier_services(&pools);
    let old = |secs| ObjectOptions { versioned: true, m_time: s3lite_time::Timestamp::from_secs_nanos(secs, 0), ..Default::default() };
    let first = write(&pools, WRITABLE_OBJECT, FIRST, old(1_700_000_000)).await;
    tier_a_version(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, &first).await;
    let second = write(&pools, WRITABLE_OBJECT, SECOND, old(1_700_000_100)).await;
    let expiry = ObjectOptions { versioned: true, expiration: ExpirationOptions { expire: true, ..Default::default() }, ..Default::default() };

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[(WRITABLE_OBJECT, &first.version_id)], expiry).await;

    assert!(errs[0].is_none(), "the version is noncurrent and due: {errs:?}");
    assert!(deleted[0].found);
    let gone = read_failure(&pools, WRITABLE_OBJECT, ObjectOptions { versioned: true, version_id: first.version_id.clone(), ..Default::default() }).await;
    assert!(is_err_version_not_found(&gone), "{gone:#}");
    assert_eq!(info_of(&pools, WRITABLE_OBJECT, versioned()).await.version_id, second.version_id, "the newer version stands");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tiered_name_whose_delete_the_bucket_refuses_keeps_the_error_and_drops_the_replication_the_request_carried() {
    let (pools, _) = writable_pools(2, 4);
    install_tier_services(&pools);
    let tiered = write(&pools, "tiered.txt", FIRST, plain()).await;
    tier_a_version(&pools, WRITABLE_BUCKET, "tiered.txt", &tiered).await;
    let refuse = eval_metadata_fn_sync(|_: &mut ObjectInfo, _: Option<Error>| (ReplicateDecision::default(), Some(Error::new(LifecycleError::LifecycleNotApplicable))));
    let options = ObjectOptions { eval_metadata_fn: Some(refuse), ..Default::default() };
    let mut request = to_delete(&[("tiered.txt", "")]);
    request[0].replicate_decision_str = "arn:aws:s3:::archive=true;false;arn:aws:s3:::archive;".into();
    let ctx = Ctx::background();

    let (deleted, errs) = pools.delete_objects(&ctx, WRITABLE_BUCKET, request, options).await;

    let err = errs[0].as_ref().expect("the refusal of the bucket is the answer");
    assert!(s3lite_errkit::has(err, &LifecycleError::LifecycleNotApplicable), "{err:#}");
    assert!(!deleted[0].found);
    assert!(deleted[0].replication_state.replicate_decision_str.is_empty(), "nothing was deleted, so nothing is left to replicate");
    assert_eq!(info_of(&pools, "tiered.txt", plain()).await.size, tiered.size, "the tiered name is still there");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_that_no_pool_holds_is_deleted_in_every_pool_and_answers_without_an_error() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools, "present.txt", FIRST, plain()).await;

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[("ghost.txt", ""), ("present.txt", "")], plain()).await;

    assert!(errs.iter().all(Option::is_none), "{errs:?}");
    assert_eq!(deleted[0].object_name, "ghost.txt");
    assert!(deleted[0].found, "a delete that reached no error counts as done");
    assert!(is_err_object_not_found(&read_failure(&pools, "present.txt", plain()).await));
}

async fn written_into_the_first_pool(pools: &ErasureServerPools, drives: &[Arc<TestDrive>], object: &str) {
    let mut body = body_of(FIRST);
    pools.server_pools[0].put_object(ObjectRef::new(WRITABLE_BUCKET, object), &mut body, plain()).await.unwrap();
    assert_eq!(drives.iter().filter(|drive| drive.endpoint.pool_idx == 0).count(), 4);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_whose_metadata_rotted_keeps_the_failure_of_the_lookup_and_nothing_is_deleted_for_it() {
    let (pools, drives) = writable_pools(2, 4);
    written_into_the_first_pool(&pools, &drives, "rotten.txt").await;
    for drive in drives.iter().filter(|drive| drive.endpoint.pool_idx == 0 && drive.endpoint.disk_idx < 3) {
        drive.hold_xl_meta(WRITABLE_BUCKET, "rotten.txt", b"not a metadata file".to_vec());
    }

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[("rotten.txt", "")], plain()).await;

    let err = errs[0].as_ref().expect("the metadata of the name cannot be read");
    assert!(s3lite_errkit::has(err, &StorageError::FileCorrupt), "{err:#}");
    assert!(!deleted[0].found);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_pools_that_both_fail_the_delete_of_one_name_leave_the_error_of_the_first_of_them() {
    let (pools, _) = configured_writable_pools(3, 4, |pool, _, drive| {
        if pool > 0 {
            drive.delete_failures.lock().push_back(StorageError::FaultyDisk);
        }
    });
    let ctx = Ctx::background();

    let (_, errs) = delete(&pools, &ctx, &[("ghost.txt", "")], plain()).await;

    assert!(errs[0].is_some(), "a pool that failed the delete is not hidden by the pool that found nothing to delete");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_no_pool_has_the_quorum_to_read_is_refused_as_a_write_quorum_loss_and_nothing_is_deleted_for_it() {
    let (pools, _) = configured_writable_pools(2, 4, |_, disk, drive| {
        if disk >= 1 {
            drive.raw_read_failure = Some(("unreadable.txt".to_string(), StorageError::DiskNotFound));
            drive.version_read_failure = Some(("unreadable.txt".to_string(), StorageError::DiskNotFound));
        }
    });
    write(&pools, "present.txt", SECOND, plain()).await;

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[("unreadable.txt", ""), ("present.txt", "")], plain()).await;

    let err = errs[0].as_ref().expect("the pools cannot say what they hold for the name");
    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(err).is_some(), "{err:#}");
    assert!(!deleted[0].found);
    assert!(errs[1].is_none() && deleted[1].found, "the other name of the request is deleted: {errs:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tiered_name_whose_drives_refuse_the_delete_keeps_the_failure_and_is_not_reported_as_found() {
    let (pools, drives) = writable_pools(2, 4);
    install_tier_services(&pools);
    let tiered = write(&pools, "tiered.txt", FIRST, plain()).await;
    tier_a_version(&pools, WRITABLE_BUCKET, "tiered.txt", &tiered).await;
    for drive in &drives {
        for _ in 0..8 {
            drive.delete_failures.lock().push_back(StorageError::FaultyDisk);
        }
    }

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[("tiered.txt", "")], plain()).await;

    let err = errs[0].as_ref().expect("the drives refused");
    assert!(!is_err_object_not_found(err) && !is_err_version_not_found(err) && !s3lite_errkit::has(err, &LifecycleError::LifecycleNotApplicable), "{err:#}");
    assert!(!deleted[0].found);
    assert_eq!(info_of(&pools, "tiered.txt", plain()).await.size, tiered.size, "the tiered name is still there");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tiered_name_the_drives_no_longer_have_is_reported_as_found_all_the_same() {
    for gone in [StorageError::FileNotFound, StorageError::FileVersionNotFound] {
        let (pools, drives) = writable_pools(2, 4);
        install_tier_services(&pools);
        let tiered = write(&pools, "tiered.txt", FIRST, plain()).await;
        tier_a_version(&pools, WRITABLE_BUCKET, "tiered.txt", &tiered).await;
        for drive in &drives {
            for _ in 0..8 {
                drive.delete_failures.lock().push_back(gone);
            }
        }

        let (deleted, errs) = delete(&pools, &Ctx::background(), &[("tiered.txt", "")], plain()).await;

        assert!(errs[0].is_none(), "{gone:?}: {errs:?}");
        assert!(deleted[0].found, "{gone:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_no_pool_holds_is_deleted_without_an_error_beside_the_name_that_is_there() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools, "present.txt", FIRST, versioned()).await;

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[("present.txt", "11111111-1111-4111-8111-111111111111")], versioned()).await;

    assert!(errs.iter().all(Option::is_none), "{errs:?}");
    assert_eq!(deleted[0].object_name, "present.txt");
}
