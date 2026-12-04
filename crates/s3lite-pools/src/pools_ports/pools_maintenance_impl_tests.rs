//! The maintenance ports of the pool layer: the cleanup of a copy a tier holds, the delete of everything under a
//! prefix, the sweep of purged records, the delete of a bucket on the peers of the node, and the usage of the
//! prefixes of a bucket - each of them answered by the node the port was built on.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool::tier_fixture_tests::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry};

/// The write of one object through the pools layer, as a client of a non-versioned bucket does it.
async fn write(pools: &ErasureServerPools) -> ObjectInfo {
    let mut body = body_of(WRITABLE_BYTES);
    pools.put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, Default::default()).await.expect("a write into healthy drives")
}

/// The buckets the node lists, by name.
async fn buckets_of(pools: &ErasureServerPools) -> Vec<String> {
    pools.list_buckets(&Ctx::background(), BucketOptions::default()).await.expect("the node lists its buckets").into_iter().map(|bucket| bucket.name).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_cleanup_of_a_remote_copy_no_drive_of_the_node_points_at_removes_nothing() {
    let (pools, _drives) = writable_pools(2, 4);
    let tier = install_tier_services(&pools);
    write(&pools).await;
    let ctx = Ctx::background();
    let tuple = TierRemoteTuple { tier: TIER_NAME.to_string(), object: "a-copy-of-another-name".to_string(), version_id: REMOTE_VERSION.to_string() };

    TierRemoteOwnership::delete_tier_tuple(&*pools, &ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, tuple).await.expect("a name whose drives hold no freed copy has nothing to clean");

    assert!(tier.removals().is_empty(), "the node asked the tier to remove no copy: {:?}", tier.removals());
}

/// The prefix of a directory whose names a test wrote: the listing host removes such a prefix of a bucket, never the
/// whole bucket (crates/s3lite-sets/src/metacache_host.rs:48 hands the pool layer the bucket and the directory prefix
/// of the entries it wants gone, crates/s3lite-metacache/src/cmd/metacache_bucket.rs:54).
const WRITABLE_DIRECTORY: &str = "archive";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_maintenance_port_removes_a_directory_prefix_of_a_bucket_from_every_pool_of_the_node() {
    let (pools, _drives) = writable_pools(2, 4);
    write(&pools).await;
    let ctx = Ctx::background();

    PoolsMaintenance::delete_all(&*pools, &ctx, WRITABLE_BUCKET, WRITABLE_DIRECTORY).await;

    let read = (&*pools).get_object_info(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions::default()).await;
    assert!(read.is_err(), "the entries under the prefix are renamed away on every drive of every set of every pool: {:?}", read.ok());
    assert_eq!(buckets_of(&pools).await, vec![WRITABLE_BUCKET.to_string()], "removing a prefix of a bucket leaves the bucket itself to the node");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_of_purged_records_leaves_a_bucket_without_records_as_it_is() {
    let (pools, _drives) = writable_pools(2, 4);
    write(&pools).await;
    let ctx = Ctx::background();

    PoolsMaintenance::sweep_purged_markers(&*pools, &ctx).await;

    assert_eq!(buckets_of(&pools).await, vec![WRITABLE_BUCKET.to_string()], "the sweep walks the buckets of the node and purges what no bucket holds");
    let read = (&*pools).get_object_info(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions::default()).await;
    assert!(read.is_ok(), "an object that was never purged is still read: {:?}", read.err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_delete_of_a_bucket_on_the_peers_of_the_node_leaves_the_bucket_of_the_node_itself() {
    let (pools, _drives) = writable_pools(2, 4);
    write(&pools).await;

    PoolsMaintenance::delete_bucket_on_peers(&*pools, "/buckets/photos").await;

    assert_eq!(buckets_of(&pools).await, vec![WRITABLE_BUCKET.to_string()], "a node without peers tells no peer to drop the bucket, and drops nothing of its own");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_usage_of_the_prefixes_of_an_empty_bucket_is_empty() {
    let (pools, _drives) = writable_pools(2, 4);
    let cancel = tokio_util::sync::CancellationToken::new();

    let usage = PoolsMaintenance::load_prefix_usage(&*pools, &cancel, WRITABLE_BUCKET).await.expect("the node scans the prefixes of its bucket");

    assert!(usage.is_empty(), "a bucket that holds no name reports no usage: {usage:?}");
}

/// The usage the scanner of a set saved for the bucket: the root and one entry of `size` bytes for each prefix.
async fn save_usage_of_set(pools: &ErasureServerPools, pool: usize, prefixes: &[(&str, i64)]) {
    let mut cache = DataUsageCache::default();
    cache.replace(WRITABLE_BUCKET, "", DataUsageEntry::default());
    for (prefix, size) in prefixes {
        cache.replace(&format!("{WRITABLE_BUCKET}/{prefix}"), WRITABLE_BUCKET, DataUsageEntry { size: *size, ..Default::default() });
    }
    let name = format!("{WRITABLE_BUCKET}/{DATA_USAGE_CACHE_NAME}");
    let saves = tokio::sync::Semaphore::new(1);
    let set = pools.server_pools[pool].sets[0].clone();
    cache.save(&saves, &tokio_util::sync::CancellationToken::new(), set, &name).await.expect("the set takes the cache of the scanner");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_usage_of_a_prefix_is_the_sum_of_what_the_sets_that_hold_it_saved() {
    let (pools, _drives) = writable_pools(2, 4);
    save_usage_of_set(&pools, 0, &[("archive", 100), ("docs__XLDIR__", 7)]).await;
    save_usage_of_set(&pools, 1, &[("archive", 40)]).await;
    let cancel = tokio_util::sync::CancellationToken::new();

    let usage = PoolsMaintenance::load_prefix_usage(&*pools, &cancel, WRITABLE_BUCKET).await.expect("the node scans the prefixes of its bucket");

    assert_eq!(usage, std::collections::HashMap::from([("archive".to_string(), 140), ("docs/".to_string(), 7)]), "the directory object is reported under its name and every set adds its share");
}

#[tokio::test(start_paused = true)]
async fn a_set_that_answers_the_read_of_its_usage_too_slowly_adds_nothing_while_the_other_sets_still_count() {
    let (pools, _drives) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 0 {
            drive.read_delay = Some((format!("buckets/{WRITABLE_BUCKET}/{DATA_USAGE_CACHE_NAME}"), std::time::Duration::from_secs(60)));
        }
    });
    save_usage_of_set(&pools, 1, &[("archive", 40)]).await;
    let cancel = tokio_util::sync::CancellationToken::new();

    let usage = PoolsMaintenance::load_prefix_usage(&*pools, &cancel, WRITABLE_BUCKET).await.expect("a scan that could not read a set skips it");

    assert_eq!(usage, std::collections::HashMap::from([("archive".to_string(), 40)]), "the slow set adds nothing, the other set adds its share");
}
