//! The listing of the buckets a node keeps for its cache: the creation time it takes from the metadata of each bucket,
//! and the listing that takes longer than the cache waits for it.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::*;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_listing_for_the_cache_takes_the_creation_of_each_bucket_from_its_metadata_unless_it_is_told_not_to() {
    let (pools, _) = writable_pools(1, 4);
    let drives_say = pools.list_buckets_for_cache(BucketOptions { no_metadata: true, ..Default::default() }).await.expect("the drives answer the buckets they hold")[0].created;
    let metadata_says = s3lite_time::Timestamp::from_secs_nanos(1_800_000_000, 0);
    pools.deps.buckets.bucket_metadata_sys.set(WRITABLE_BUCKET, BucketMetadata { name: WRITABLE_BUCKET.into(), created: metadata_says, ..Default::default() });

    let with = pools.list_buckets_for_cache(BucketOptions::default()).await.expect("the drives answer the buckets they hold");
    let without = pools.list_buckets_for_cache(BucketOptions { no_metadata: true, ..Default::default() }).await.expect("the drives answer the buckets they hold");

    assert_eq!(with.iter().map(|bucket| bucket.name.as_str()).collect::<Vec<_>>(), [WRITABLE_BUCKET]);
    assert_eq!(with[0].created, metadata_says, "the metadata of the bucket says when it was created");
    assert_eq!(without[0].created, drives_say, "the listing that asked for no metadata keeps the time its drives reported");
    assert_ne!(drives_say, metadata_says);
}

#[tokio::test(start_paused = true)]
async fn a_listing_that_lasts_longer_than_the_cache_waits_for_it_ends_with_a_deadline() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| drive.volume_listing_delay = Some(Duration::from_secs(30)));

    let error = pools.list_buckets_for_cache(BucketOptions::default()).await.expect_err("the drives do not answer within the wait of the cache");

    assert!(error.to_string().contains("deadline exceeded"), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_whose_metadata_cannot_be_read_keeps_the_creation_time_its_drives_reported() {
    let reported = s3lite_time::Timestamp::from_secs_nanos(1_650_000_000, 0);
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| {
        drive.raw_read_failure = Some(("buckets/orphan-bucket/.metadata.bin".to_string(), StorageError::FileCorrupt));
        drive.seed_volumes(&[VolInfo { name: "orphan-bucket".into(), created: reported, ..Default::default() }]);
    });

    let listed = pools.list_buckets_for_cache(BucketOptions::default()).await.expect("the drives answer the buckets they hold");

    let orphan = listed.iter().find(|bucket| bucket.name == "orphan-bucket").expect("the drives hold the bucket");
    assert_eq!(orphan.created, reported, "the metadata that cannot be read says nothing");
    assert!(listed.iter().any(|bucket| bucket.name == WRITABLE_BUCKET));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listing_for_the_cache_whose_drives_refuse_their_volumes_ends_with_that_refusal() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| drive.volume_listing_failure = Some(StorageError::FaultyDisk));

    let error = pools.list_buckets_for_cache(BucketOptions::default()).await.expect_err("no drive lists its volumes");

    assert!(!error.to_string().contains("deadline exceeded"), "the drives answered, and refused: {error:#}");
}
