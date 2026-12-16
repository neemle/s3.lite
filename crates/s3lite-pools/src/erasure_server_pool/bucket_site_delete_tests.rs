//! The delete of a bucket that site replication carries out: the record written before anything is removed, the buckets
//! a delete of a peer or a forced delete keeps, the restore of a bucket a drive still holds and the failures of each step.
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::{WRITABLE_BUCKET, configured_writable_pools, writable_pools};
use crate::prelude::Result;
use crate::{
    BUCKET_METADATA_FILE, BucketMetadata, ENABLED_BUCKET_OBJECT_LOCK_CONFIG, ErasureServerPools, new_bucket_metadata, read_config, save_config,
};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::objnames::DELETED_BUCKETS_PREFIX;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::cmd::{DeleteBucketOptions, MARK_DELETE, ObjectLayer, SrBucketDelete};
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use std::sync::Arc;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{BucketNotEmpty, BucketOptions, StorageError};

fn made_at() -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000, 0)
}

/// Writes the metadata record of `name` with its creation time to the drives.
async fn record_metadata(pools: &Arc<ErasureServerPools>, name: &str, created: Timestamp, lock_enabled: bool) {
    let api: Arc<dyn ObjectLayer> = pools.arc();
    let mut metadata = BucketMetadata { name: name.into(), created, lock_enabled, ..new_bucket_metadata(name) };
    metadata.save(pools.deps.host, &Ctx::background(), &api).await.unwrap();
}

/// The node of four drives whose `WRITABLE_BUCKET` has its metadata record.
async fn node(configure: impl Fn(usize, usize, &mut TestDrive)) -> Arc<ErasureServerPools> {
    let (pools, _) = configured_writable_pools(1, 4, configure);
    record_metadata(&pools, WRITABLE_BUCKET, made_at(), false).await;
    pools
}

fn own_delete() -> SrBucketDelete {
    SrBucketDelete::local("group".into())
}

fn peer_delete(created: Timestamp) -> SrBucketDelete {
    SrBucketDelete { target_created_at: created, deleted_at: Timestamp::from_secs_nanos(1_700_000_100, 0), ..own_delete() }
}

fn marked(record: SrBucketDelete) -> DeleteBucketOptions {
    DeleteBucketOptions { sr_delete_op: MARK_DELETE, sr_delete: Some(record), ..Default::default() }
}

async fn delete(pools: &ErasureServerPools, options: DeleteBucketOptions) -> Result<()> {
    pools.delete_bucket(&Ctx::background(), WRITABLE_BUCKET, options).await
}

async fn exists(pools: &ErasureServerPools, bucket: &str) -> bool {
    pools.get_bucket_info(&Ctx::background(), bucket, BucketOptions { no_metadata: true, ..Default::default() }).await.is_ok()
}

async fn kept(pools: &Arc<ErasureServerPools>) -> Option<SrBucketDelete> {
    let api: Arc<dyn ObjectLayer> = pools.arc();
    let document = read_config(&Ctx::background(), &api, &SrBucketDelete::path(WRITABLE_BUCKET)).await.ok()?;
    Some(serde_json::from_slice(&document).unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_this_site_is_written_down_with_the_bucket_it_removes_and_owed_to_the_peers() {
    let pools = node(|_, _, _| {}).await;

    delete(&pools, marked(own_delete())).await.unwrap();

    assert!(!exists(&pools, WRITABLE_BUCKET).await);
    let record = kept(&pools).await.expect("the delete is written down");
    assert_eq!((record.target_created_at, record.retry), (made_at(), true));
    assert!(record.deleted_at > made_at());
    assert!(exists(&pools, &path_join(&[pools.sys().meta(), BUCKET_META_PREFIX, DELETED_BUCKETS_PREFIX, WRITABLE_BUCKET])).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_a_peer_removes_the_bucket_it_names_and_owes_nobody() {
    let pools = node(|_, _, _| {}).await;

    delete(&pools, marked(peer_delete(made_at()))).await.unwrap();

    assert!(!exists(&pools, WRITABLE_BUCKET).await);
    assert!(!kept(&pools).await.expect("the delete is written down").retry);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_without_a_marker_only_keeps_its_record() {
    let pools = node(|_, _, _| {}).await;

    delete(&pools, DeleteBucketOptions { sr_delete: Some(own_delete()), ..Default::default() }).await.unwrap();

    assert!(!exists(&pools, WRITABLE_BUCKET).await);
    assert!(kept(&pools).await.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_a_bucket_whose_identity_is_not_known_removes_nothing() {
    let (pools, _) = writable_pools(1, 4);
    let refused = |result: Result<()>| assert!(format!("{:#}", result.unwrap_err()).contains("identity is unknown or changed"));

    refused(delete(&pools, marked(own_delete())).await);
    record_metadata(&pools, WRITABLE_BUCKET, Timestamp::epoch(), false).await;
    refused(delete(&pools, marked(own_delete())).await);
    record_metadata(&pools, "another", made_at(), false).await;
    let api: Arc<dyn ObjectLayer> = pools.arc();
    let path = |name: &str| path_join(&[BUCKET_META_PREFIX, name, BUCKET_METADATA_FILE]);
    let other = read_config(&Ctx::background(), &api, &path("another")).await.unwrap();
    save_config(&Ctx::background(), &api, &path(WRITABLE_BUCKET), &other).await.unwrap();
    refused(delete(&pools, marked(own_delete())).await);
    record_metadata(&pools, WRITABLE_BUCKET, made_at(), false).await;
    refused(delete(&pools, marked(peer_delete(Timestamp::from_secs_nanos(1_600_000_000, 0)))).await);

    assert!(exists(&pools, WRITABLE_BUCKET).await);
    assert!(kept(&pools).await.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_a_peer_or_a_forced_one_never_removes_a_bucket_with_object_lock() {
    let pools = node(|_, _, _| {}).await;
    record_metadata(&pools, WRITABLE_BUCKET, made_at(), true).await;

    let forced = DeleteBucketOptions { force: true, ..marked(own_delete()) };
    for options in [marked(peer_delete(made_at())), forced] {
        let error = delete(&pools, options).await.unwrap_err();
        assert!(s3lite_errkit::find::<_, BucketNotEmpty>(&error).is_some(), "{error:#}");
    }
    assert!(exists(&pools, WRITABLE_BUCKET).await);

    delete(&pools, marked(own_delete())).await.expect("an empty bucket of this site is deleted as before");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_forced_delete_of_this_site_is_carried_out_without_a_restore() {
    let pools = node(|_, _, _| {}).await;

    delete(&pools, DeleteBucketOptions { force: true, ..marked(own_delete()) }).await.unwrap();

    assert!(!exists(&pools, WRITABLE_BUCKET).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_that_cannot_be_written_down_removes_nothing() {
    let record = SrBucketDelete::path(WRITABLE_BUCKET);
    let pools = node(|_, _, drive| drive.object_write_failure = Some((record.clone(), StorageError::DiskFull))).await;

    delete(&pools, marked(own_delete())).await.unwrap_err();

    assert!(exists(&pools, WRITABLE_BUCKET).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_one_drive_still_holds_is_made_again_on_the_others() {
    let pools = node(|_, disk, drive| {
        if disk == 0 {
            drive.volume_deletion_failure = Some(StorageError::DiskFull);
        }
    })
    .await;

    let error = delete(&pools, marked(own_delete())).await.unwrap_err();

    assert!(s3lite_errkit::find::<_, BucketNotEmpty>(&error).is_some(), "{error:#}");
    assert!(exists(&pools, WRITABLE_BUCKET).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_that_cannot_be_made_again_reports_that_failure() {
    let pools = node(|_, disk, drive| {
        if disk == 0 {
            drive.volume_deletion_failure = Some(StorageError::DiskFull);
        }
        drive.volume_creation_failure = Some(StorageError::DiskAccessDenied);
    })
    .await;

    let error = delete(&pools, marked(own_delete())).await.unwrap_err();

    assert!(s3lite_errkit::find::<_, BucketNotEmpty>(&error).is_none(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_that_cannot_be_made_fails_only_the_delete_that_is_owed_to_the_peers() {
    let refusing = |_, _, drive: &mut TestDrive| drive.volume_creation_failure = Some(StorageError::DiskAccessDenied);

    let pools = node(refusing).await;
    delete(&pools, marked(own_delete())).await.unwrap_err();
    assert!(!kept(&pools).await.expect("the delete is written down").retry, "nothing is owed for a delete that failed");

    let pools = node(refusing).await;
    delete(&pools, marked(peer_delete(made_at()))).await.expect("the peer that asked keeps the delete itself");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_a_peer_keeps_a_bucket_that_holds_an_object_lock_document() {
    let pools = node(|_, _, _| {}).await;
    let api: Arc<dyn ObjectLayer> = pools.arc();
    let mut metadata = BucketMetadata {
        name: WRITABLE_BUCKET.into(),
        created: made_at(),
        object_lock_config_xml: ENABLED_BUCKET_OBJECT_LOCK_CONFIG.to_vec(),
        ..new_bucket_metadata(WRITABLE_BUCKET)
    };
    metadata.save(pools.deps.host, &Ctx::background(), &api).await.unwrap();

    let error = delete(&pools, marked(peer_delete(made_at()))).await.unwrap_err();

    assert!(s3lite_errkit::find::<_, BucketNotEmpty>(&error).is_some(), "{error:#}");
    assert!(exists(&pools, WRITABLE_BUCKET).await);
}
