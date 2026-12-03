//! The backlog of the replications that failed on this node: what enters it, what a stopped or
//! full backlog refuses, and the file on the drives its entries are saved to and read from.
use super::*;
use crate::admin_types;
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::object_doubles_tests::{SourceObjects, with_replication_state};
use crate::bucket_replication::pool_sizing::PoolSizing;
use crate::bucket_replication::target_workflow_tests::ARN;
use crate::bucket_replication::target_workflow_tests::app_with_events;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::Duration;

const VERSION: &str = "00000000-0000-4000-8000-000000000001";

/// The statistics routines of a pool are not what these tests are about: their context is born canceled.
fn quiet_stats(app: &'static AppState, objects: &Arc<SourceObjects>) -> Arc<ReplicationStats> {
    let stats_ctx = Ctx::background().child();
    stats_ctx.cancel();
    new_replication_stats(app, &stats_ctx, objects.clone() as Arc<dyn ObjectLayer>)
}

/// A pool with no worker and no background routine: the backlog and its routines belong to the test.
fn pool_on(app: &'static AppState) -> Arc<ReplicationPool> {
    let objects = Arc::new(SourceObjects::default());
    let sizing = PoolSizing { workers: 0, failed_workers: 0, max_workers: 4, max_l_workers: 1, priority: "auto".to_string() };
    let stats = quiet_stats(app, &objects);
    Arc::new_cyclic(|me| ReplicationPool::new(Ctx::background(), objects as Arc<dyn ObjectLayer>, &sizing, stats, app, me.clone()))
}

fn pool() -> Arc<ReplicationPool> {
    let (app, _notices) = app_with_events();
    with_bucket_configs(app, BucketConfigs::default());
    pool_on(app)
}

/// A pool whose node has the registry of replication targets installed, which is what a look at the
/// backlog of failed objects is checked against.
fn pool_with_targets() -> (Arc<ReplicationPool>, Arc<BucketTargetSys>) {
    let (app, _notices) = app_with_events();
    with_bucket_configs(app, BucketConfigs::default());
    let registry = with_replication_state(app);
    (pool_on(app), registry)
}

fn entry(bucket: &str, object: &str, version: &str, retry_count: i32) -> MRFReplicateEntry {
    MRFReplicateEntry { bucket: bucket.to_string(), object: object.to_string(), version_id: version.to_string(), retry_count, sz: 7, ..Default::default() }
}

fn one_entry(version: &str) -> HashMap<String, MRFReplicateEntry> {
    let mut entries = HashMap::new();
    entries.insert(version.to_string(), entry("bucket", "year/report.csv", version, 1));
    entries
}

/// The four bytes a file of failed objects starts with.
fn header(format: u16, version: u16) -> Vec<u8> {
    let mut bytes = vec![0u8; 4];
    bytes[0..2].copy_from_slice(&format.to_le_bytes());
    bytes[2..4].copy_from_slice(&version.to_le_bytes());
    bytes
}

fn stream(bytes: Vec<u8>) -> Box<dyn tokio::io::AsyncRead + Unpin + Send> {
    Box::new(std::io::Cursor::new(bytes)) as Box<dyn tokio::io::AsyncRead + Unpin + Send>
}

#[tokio::test]
async fn a_failed_object_that_reached_the_retry_limit_is_left_to_the_scanner() {
    let pool = pool();
    pool.queue_mrf_save(entry("bucket", "year/report.csv", VERSION, MRF_RETRY_LIMIT + 1));
    assert_eq!(pool.stats.mrf_stats.total_dropped_count.load(Ordering::SeqCst), 1, "the entry that is given up on is counted as dropped");
    assert_eq!(pool.stats.mrf_stats.total_dropped_bytes.load(Ordering::SeqCst), 7, "so are the bytes it carried");
    assert!(pool.mrf_save.receiver.lock().await.try_recv().is_err(), "and it never reaches the backlog");
    pool.ctx.cancel();
}

#[tokio::test]
async fn a_failed_object_is_kept_until_the_saving_routine_stops() {
    let pool = pool();
    pool.queue_mrf_save(entry("bucket", "year/report.csv", VERSION, 1));
    let kept = pool.mrf_save.receiver.lock().await.recv().await.expect("the entry waits in the backlog of the node");
    assert_eq!((kept.bucket.as_str(), kept.object.as_str()), ("bucket", "year/report.csv"));

    pool.mrf_stop.sender.try_send(()).unwrap();
    pool.queue_mrf_save(entry("bucket", "another.csv", VERSION, 1));
    assert!(pool.mrf_save.receiver.lock().await.try_recv().is_err(), "a node that is done saving takes no entry anymore");
    assert_eq!(pool.stats.mrf_stats.total_dropped_count.load(Ordering::SeqCst), 0, "refusing an entry is not dropping it");
    pool.ctx.cancel();
}

#[tokio::test]
async fn a_failed_object_collected_after_its_context_is_gone_is_never_queued() {
    let pool = pool();
    let ctx = Ctx::background();
    ctx.cancel();
    pool.queue_mrf_save_with_ctx(&ctx, entry("bucket", "year/report.csv", VERSION, 1));
    assert!(pool.mrf_save.receiver.lock().await.try_recv().is_err(), "a node that is already stopping takes no new entry into its backlog");
    assert_eq!(pool.stats.mrf_stats.total_dropped_count.load(Ordering::SeqCst), 0, "a node that is stopping is not a dropped entry");
    pool.ctx.cancel();
}

#[tokio::test]
async fn a_backlog_that_is_full_drops_the_failed_object() {
    let pool = pool();
    let mut kept = 0;
    while pool.stats.mrf_stats.total_dropped_count.load(Ordering::SeqCst) == 0 {
        pool.queue_mrf_save(entry("bucket", "year/report.csv", &format!("v{kept}"), 0));
        kept += 1;
    }
    assert!(kept > 0);
    assert_eq!(pool.mrf_save.sender.capacity(), 0, "the backlog of a node is full once every place of its queue is taken");
    assert_eq!(pool.stats.mrf_stats.total_dropped_count.load(Ordering::SeqCst), 1, "the entry that did not fit is dropped");
    assert_eq!(pool.stats.mrf_stats.total_dropped_bytes.load(Ordering::SeqCst), 7);
    pool.ctx.cancel();
}

#[tokio::test]
async fn the_file_of_the_backlog_is_named_after_this_node_in_the_system_metadata() {
    let pool = pool();
    let (directory, file) = pool.mrf_location();
    assert_eq!(directory, pool.obj_layer.sys_dirs().meta().to_string(), "the backlog lives in the metadata directory of the drives");
    assert!(file.starts_with(&*REPLICATION_MRF_DIR), "{file}");
    assert!(file.ends_with(".bin"), "one file per node");
    pool.ctx.cancel();
}

#[tokio::test]
async fn a_backlog_file_that_does_not_start_with_a_header_is_empty() {
    assert!(ReplicationPool::read_mrf(stream(Vec::new())).await.is_err(), "no bytes at all");
    assert!(ReplicationPool::read_mrf(stream(vec![1, 2, 3])).await.is_err(), "a header cut short");
    pool().ctx.cancel();
}

#[tokio::test]
async fn a_backlog_file_of_another_format_or_version_is_not_read() {
    let good = header(MRF_META_FORMAT as u16, MRF_META_VERSION as u16);
    let other_format = header(MRF_META_FORMAT as u16 + 1, MRF_META_VERSION as u16);
    let other_version = header(MRF_META_FORMAT as u16, MRF_META_VERSION as u16 + 1);
    assert_eq!(ReplicationPool::read_mrf(stream(other_format)).await.unwrap_err().to_string(), "replication mrf: unknown format: 2");
    assert_eq!(ReplicationPool::read_mrf(stream(other_version)).await.unwrap_err().to_string(), "replication mrf: unknown version: 2");
    assert!(ReplicationPool::read_mrf(stream(good)).await.is_ok(), "the version this node writes is the version it reads");
    pool().ctx.cancel();
}

#[tokio::test]
async fn a_backlog_file_whose_body_is_not_the_entries_is_read_as_empty() {
    let mut bytes = header(MRF_META_FORMAT as u16, MRF_META_VERSION as u16);
    bytes.extend_from_slice(b"not msgpack at all");
    let read = ReplicationPool::read_mrf(stream(bytes)).await.unwrap();
    assert!(read.entries.is_empty(), "a body this node cannot parse is an empty backlog");
    pool().ctx.cancel();
}

#[tokio::test]
async fn the_entries_of_a_backlog_file_come_back_with_their_versions() {
    let mut bytes = header(MRF_META_FORMAT as u16, MRF_META_VERSION as u16);
    let stored = MRFReplicateEntries { entries: one_entry(VERSION), version: MRF_META_VERSION };
    bytes.extend_from_slice(&stored.marshal_msg(Vec::new()).unwrap());
    let read = ReplicationPool::read_mrf(stream(bytes)).await.unwrap();
    assert_eq!(read.version, MRF_META_VERSION);
    let kept = read.entries.get(VERSION).expect("the version of the entry is its key");
    assert_eq!((kept.bucket.as_str(), kept.object.as_str(), kept.retry_count), ("bucket", "year/report.csv", 1));
    pool().ctx.cancel();
}

#[tokio::test]
async fn the_backlog_of_a_node_without_a_drive_is_empty() {
    let pool = pool();
    assert!(pool.load_mrf().await.entries.is_empty(), "nothing was ever saved on this node");
    pool.queue_mrf_heal().await;
    assert!(pool.mrf_replica.receiver.lock().await.try_recv().is_err(), "an empty backlog heals nothing");
    pool.ctx.cancel();
}

#[tokio::test]
async fn a_failed_object_that_is_no_longer_there_is_not_healed() {
    let pool = pool();
    pool.heal_mrf_entry(VERSION, &entry("bucket", "gone.csv", VERSION, 1)).await;
    assert!(pool.mrf_replica.receiver.lock().await.try_recv().is_err(), "a version the source no longer has is dropped, unless it is a delete marker");
    pool.ctx.cancel();
}

#[tokio::test]
async fn the_failed_objects_are_counted_and_saved_as_one_file() {
    let pool = pool();
    pool.save_mrf_entries(&Ctx::background(), &HashMap::new()).await;
    assert_eq!(pool.stats.mrf_stats.last_failed_count.load(Ordering::SeqCst), 0, "an empty set is still reported");

    pool.save_mrf_entries(&Ctx::background(), &one_entry(VERSION)).await;
    assert_eq!(pool.stats.mrf_stats.last_failed_count.load(Ordering::SeqCst), 1, "the last save is what the node reports");
    pool.ctx.cancel();
}

#[tokio::test]
async fn saving_the_backlog_heals_the_entries_it_saves_and_forgets_them() {
    let pool = pool();
    let mut entries = HashMap::new();
    pool.save_mrf_to_disk(&mut entries).await;
    assert!(entries.is_empty(), "nothing was collected, so nothing was written");
    assert_eq!(pool.stats.mrf_stats.last_failed_count.load(Ordering::SeqCst), 0);

    let mut entries = one_entry(VERSION);
    pool.save_mrf_to_disk(&mut entries).await;
    assert!(entries.is_empty(), "the entries that were saved are forgotten");
    assert_eq!(pool.stats.mrf_stats.last_failed_count.load(Ordering::SeqCst), 1);
    pool.ctx.cancel();
}

#[tokio::test]
async fn a_pool_that_is_stopping_saves_the_backlog_without_healing_it() {
    let pool = pool();
    pool.ctx.cancel();
    let mut entries = one_entry(VERSION);
    pool.save_mrf_to_disk(&mut entries).await;
    assert!(entries.is_empty(), "the entries are still written out on the way out");
    assert_eq!(pool.stats.mrf_stats.last_failed_count.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn many_failed_objects_are_saved_before_the_save_interval_is_over() {
    let pool = pool();
    pool.mrf_max_entries.store(2, Ordering::SeqCst);
    let mut entries = HashMap::new();
    pool.collect_mrf(&mut entries, entry("bucket", "one.csv", "v1", 1)).await;
    assert_eq!(entries.len(), 1, "one entry is only collected");
    pool.collect_mrf(&mut entries, entry("bucket", "two.csv", "v2", 1)).await;
    assert!(entries.is_empty(), "as many entries as the node allows are saved at once");
    assert_eq!(pool.stats.mrf_stats.last_failed_count.load(Ordering::SeqCst), 2);
    pool.ctx.cancel();
}

#[tokio::test(start_paused = true)]
async fn the_saving_routine_collects_saves_on_the_interval_and_ends_with_the_pool() {
    let pool = pool();
    let routine = {
        let saving = pool.clone();
        tokio::spawn(async move { saving.persist_mrf().await })
    };
    tokio::task::yield_now().await;
    pool.queue_mrf_save(entry("bucket", "year/report.csv", VERSION, 1));
    for _ in 0..4 {
        tokio::task::yield_now().await;
    }
    tokio::time::advance(MRF_SAVE_INTERVAL).await;
    for _ in 0..4 {
        tokio::task::yield_now().await;
    }
    assert_eq!(pool.stats.mrf_stats.last_failed_count.load(Ordering::SeqCst), 1, "the interval wrote the entry out");

    pool.ctx.cancel();
    routine.await.unwrap();
    let _ = pool.mrf_save.receiver.lock().await.try_recv();
    assert!(pool.mrf_stop.receiver.lock().await.try_recv().is_ok(), "the routine closed the queue it reads");
}

#[tokio::test(start_paused = true)]
async fn the_healing_routine_skips_the_backlog_while_this_node_has_no_target_to_reach() {
    let (pool, _registry) = pool_with_targets();
    pool.mrf_queue_interval.store(1, Ordering::SeqCst);
    let routine = {
        let healing = pool.clone();
        tokio::spawn(async move { healing.process_mrf().await })
    };
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_millis(1)).await;
    for _ in 0..4 {
        tokio::task::yield_now().await;
    }
    assert!(pool.all_targets_offline(), "a node without a single target has nothing to heal");
    pool.ctx.cancel();
    routine.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn the_healing_routine_looks_at_the_backlog_again_as_soon_as_a_target_is_reachable() {
    let (pool, registry) = pool_with_targets();
    registry.targets_map.lock().insert("bucket".to_string(), vec![admin_types::BucketTarget { arn: ARN.to_string(), endpoint: "replica.example.test".to_string(), secure: true, ..Default::default() }]);
    pool.mrf_queue_interval.store(1, Ordering::SeqCst);
    assert!(!pool.all_targets_offline(), "one reachable target is enough to try again");

    let routine = {
        let healing = pool.clone();
        tokio::spawn(async move { healing.process_mrf().await })
    };
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_millis(1)).await;
    for _ in 0..4 {
        tokio::task::yield_now().await;
    }
    pool.ctx.cancel();
    routine.await.unwrap();
}
