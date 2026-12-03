//! The workers of a replication pool: the counts a pool starts with, how a task reaches a worker
//! queue, and what the pool does with a task none of its queues could take.
use super::*;
use crate::*;
use crate::bucket_replication::pool_sizing::PoolSizing;
use crate::bucket_replication::target_replication::capped;
use crate::bucket_replication::bucket_config_doubles_tests::{with_bucket_configs, BucketConfigs};
use crate::bucket_replication::object_doubles_tests::SourceObjects;
use crate::bucket_replication::target_workflow_tests::app_with_events;
use crate::internal::bucket::replication;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::usage::DeletedObject;
use std::sync::atomic::{AtomicI32, Ordering};

const VERSION: &str = "00000000-0000-4000-8000-000000000001";

/// The statistics routines of a pool are not what these tests are about: their context is born canceled.
fn quiet_stats(app: &'static AppState, objects: &Arc<SourceObjects>) -> Arc<ReplicationStats> {
    let stats_ctx = Ctx::background().child();
    stats_ctx.cancel();
    new_replication_stats(app, &stats_ctx, objects.clone() as Arc<dyn ObjectLayer>)
}

/// A pool with no worker and no background routine: every queue of the pool belongs to the test.
fn pool(priority: &str, max_workers: usize, max_l_workers: usize) -> Arc<ReplicationPool> {
    let (app, _notices) = app_with_events();
    with_bucket_configs(app, BucketConfigs::default());
    let objects = Arc::new(SourceObjects::default());
    let sizing = PoolSizing { workers: 0, failed_workers: 0, max_workers, max_l_workers, priority: priority.to_string() };
    let stats = quiet_stats(app, &objects);
    Arc::new_cyclic(|me| ReplicationPool::new(Ctx::background(), objects as Arc<dyn ObjectLayer>, &sizing, stats, app, me.clone()))
}

fn object_task(bucket: &str, object: &str, size: i64) -> ReplicateObjectInfo {
    ReplicateObjectInfo { bucket: bucket.to_string(), name: object.to_string(), size, version_id: VERSION.to_string(), ..Default::default() }
}

fn delete_task(bucket: &str) -> DeletedObjectReplicationInfo {
    DeletedObjectReplicationInfo { bucket: bucket.to_string(), deleted_object: DeletedObject { object_name: "year/report.csv".to_string(), ..Default::default() }, ..Default::default() }
}

/// A queue of the pool that nothing consumes, so that a test can watch what arrives.
fn idle_queue(pool: &ReplicationPool, large: bool) -> SharedQueue<Box<dyn ReplicationWorkerOperation>> {
    let queue = SharedQueue::new(1);
    if large { pool.lrgworkers.write().push(queue.sender.clone()); } else { pool.workers.write().push(queue.sender.clone()); }
    queue
}

fn fill(queue: &SharedQueue<Box<dyn ReplicationWorkerOperation>>, object: &str) {
    queue.sender.try_send(Box::new(object_task("bucket", object, 1)) as Box<dyn ReplicationWorkerOperation>).unwrap();
}

#[tokio::test]
async fn the_workers_a_pool_starts_with_are_the_counts_of_its_priority_capped_by_the_maximum() {
    let (app, _notices) = app_with_events();
    let objects = Arc::new(SourceObjects::default());
    let ctx = Ctx::background();
    let stats = quiet_stats(app, &objects);
    let pool = new_replication_pool(ctx.clone(), objects as Arc<dyn ObjectLayer>, ReplicationPoolOpts { priority: "fast".to_string(), max_workers: 2, max_l_workers: 1 }, stats, app);
    assert_eq!(*pool.priority.read(), "fast");
    assert_eq!(pool.max_workers.load(Ordering::SeqCst), 2);
    assert_eq!(pool.workers.read().len(), capped(WORKER_MAX_LIMIT, 2), "the fast priority starts at its limit");
    assert_eq!(pool.mrf_worker_size.load(Ordering::SeqCst), capped(MRF_WORKER_MAX_LIMIT, 2));
    assert_eq!(pool.lrgworkers.read().len(), 1, "the large workers are the number the node asked for");
    ctx.cancel();
}

#[tokio::test]
async fn a_pool_without_a_priority_replicates_at_the_automatic_priority() {
    let (app, _notices) = app_with_events();
    let objects = Arc::new(SourceObjects::default());
    let ctx = Ctx::background();
    let stats = quiet_stats(app, &objects);
    let pool = new_replication_pool(ctx.clone(), objects as Arc<dyn ObjectLayer>, ReplicationPoolOpts { priority: String::new(), max_workers: 1, max_l_workers: 1 }, stats, app);
    assert_eq!(*pool.priority.read(), "auto", "an empty priority means the automatic one");
    assert_eq!(pool.max_workers.load(Ordering::SeqCst), 1, "the pool keeps the maximum the node asked for");
    assert_eq!(pool.workers.read().len(), capped(WORKER_AUTO_DEFAULT, 1));
    ctx.cancel();
}

#[tokio::test]
async fn a_resize_moves_the_workers_only_when_their_number_is_still_the_one_expected() {
    let pool = pool("auto", 8, 4);
    pool.resize_workers(3, 0);
    assert_eq!(pool.workers.read().len(), 3);
    pool.resize_workers(6, 2);
    assert_eq!(pool.workers.read().len(), 3, "another resize won the lock");
    pool.resize_workers(3, 0);
    assert_eq!(pool.workers.read().len(), 3, "the pool already has the workers asked for");
    pool.resize_workers(0, 3);
    assert_eq!(pool.workers.read().len(), 3, "a pool always keeps at least one worker");
    pool.resize_workers(1, 3);
    assert_eq!(pool.workers.read().len(), 1, "the surplus workers are closed");
    pool.ctx.cancel();
}

#[tokio::test]
async fn the_priority_of_a_running_pool_sets_the_regular_the_failed_and_the_large_workers() {
    let pool = pool("auto", 4, 0);
    pool.resize_worker_priority("slow", 3, 0);
    assert_eq!(*pool.priority.read(), "slow");
    assert_eq!(pool.max_workers.load(Ordering::SeqCst), 3);
    assert_eq!(pool.workers.read().len(), capped(WORKER_MIN_LIMIT, 3));
    assert_eq!(pool.mrf_worker_size.load(Ordering::SeqCst), capped(MRF_WORKER_MIN_LIMIT, 3));
    assert_eq!(pool.lrgworkers.read().len(), LARGE_WORKER_COUNT, "no maximum for the large workers means the default set");

    pool.resize_worker_priority("auto", 0, 2);
    assert_eq!(pool.workers.read().len(), capped(WORKER_MIN_LIMIT, 3) + 1, "the automatic priority grows one worker at a time");
    assert_eq!(pool.mrf_worker_size.load(Ordering::SeqCst), 3, "the automatic priority grows the workers of the failed objects one at a time too");
    assert_eq!(pool.lrgworkers.read().len(), 2);
    pool.ctx.cancel();
}

#[tokio::test]
async fn a_worker_runs_the_task_it_takes_and_ends_when_its_queue_closes() {
    let pool = pool("auto", 4, 1);
    let queue = SharedQueue::new(4);
    queue.sender.send(Box::new(object_task("bucket", "object", 10)) as Box<dyn ReplicationWorkerOperation>).await.unwrap();
    queue.receiver.lock().await.close();

    let tracker = Arc::new(AtomicI32::new(0));
    pool.clone().run_worker(WorkerKind::Standard, queue.receiver.clone(), tracker.clone()).await;
    assert_eq!(tracker.load(Ordering::SeqCst), 0, "the worker counted the task while it ran and let go afterwards");
    assert!(pool.stats.q_cache.rw_mutex.read().bucket_stats.contains_key("bucket"), "a task of the regular queue is counted in the queue statistics");
    pool.ctx.cancel();
}

#[tokio::test]
async fn a_worker_of_the_failed_objects_ends_when_it_is_told_to_stop() {
    let pool = pool("auto", 4, 1);
    pool.mrf_worker_kill.sender.send(()).await.unwrap();
    pool.clone().add_mrf_worker().await;
    assert_eq!(pool.active_mrf_workers(), 0, "the worker left before taking any task");
    pool.ctx.cancel();
}

#[tokio::test]
async fn a_worker_ends_with_the_context_of_the_pool_without_waiting_for_a_task() {
    let pool = pool("auto", 4, 1);
    let queue = SharedQueue::new(4);
    queue.sender.send(Box::new(object_task("bucket", "object", 10)) as Box<dyn ReplicationWorkerOperation>).await.unwrap();
    pool.ctx.cancel();

    let tracker = Arc::new(AtomicI32::new(0));
    pool.clone().run_worker(WorkerKind::Standard, queue.receiver.clone(), tracker.clone()).await;
    assert_eq!(tracker.load(Ordering::SeqCst), 0, "the task waiting in the queue was not started");
}

#[tokio::test]
async fn a_task_that_is_neither_an_object_nor_a_delete_is_reported_and_dropped() {
    struct NotAReplicationTask;
    impl ReplicationWorkerOperation for NotAReplicationTask {
        fn to_mrf_entry(&self) -> MRFReplicateEntry {
            MRFReplicateEntry::default()
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
    }

    let pool = pool("auto", 4, 1);
    let tracker = AtomicI32::new(0);
    pool.run_task(WorkerKind::Standard, &NotAReplicationTask, &tracker).await;
    pool.run_task(WorkerKind::Mrf, &NotAReplicationTask, &tracker).await;
    assert_eq!(tracker.load(Ordering::SeqCst), 0);

    // A worker of the failed objects heals objects; a delete it is handed is not one of them.
    pool.run_task(WorkerKind::Mrf, &delete_task("bucket"), &tracker).await;
    assert_eq!(tracker.load(Ordering::SeqCst), 0);
    assert!(!pool.stats.q_cache.rw_mutex.read().bucket_stats.contains_key("bucket"), "the delete never reached a replication");
    pool.ctx.cancel();
}

#[tokio::test]
async fn a_delete_of_the_regular_queue_is_counted_and_one_of_a_large_worker_is_not() {
    let pool = pool("auto", 4, 1);
    let tracker = AtomicI32::new(0);
    pool.run_task(WorkerKind::Standard, &delete_task("regular-bucket"), &tracker).await;
    assert!(pool.stats.q_cache.rw_mutex.read().bucket_stats.contains_key("regular-bucket"), "the queue statistics follow the regular workers");
    pool.run_task(WorkerKind::Large, &delete_task("large-bucket"), &tracker).await;
    assert!(!pool.stats.q_cache.rw_mutex.read().bucket_stats.contains_key("large-bucket"), "the large workers do not count deletes");
    assert_eq!(tracker.load(Ordering::SeqCst), 0);
    pool.ctx.cancel();
}

#[tokio::test]
async fn a_pool_without_workers_has_no_queue_for_a_task() {
    let pool = pool("auto", 4, 1);
    assert!(pool.get_worker_ch("bucket", "object", 10).is_none());
    pool.queue_replica_task(object_task("bucket", "object", 10));
    assert!(pool.mrf_save.receiver.lock().await.try_recv().is_err(), "a task with nowhere to go is not even sent to the backlog of the node");
    pool.ctx.cancel();
}

#[tokio::test]
async fn every_task_of_one_object_reaches_the_same_worker() {
    let pool = pool("auto", 4, 1);
    let first = SharedQueue::new(4);
    let second = SharedQueue::new(4);
    pool.workers.write().extend([first.sender.clone(), second.sender.clone()]);
    for _ in 0..2 {
        pool.queue_replica_task(object_task("bucket", "year/report.csv", 10));
    }
    let mut first_rx = first.receiver.lock().await;
    let first_taken = first_rx.try_recv().is_ok() as usize + first_rx.try_recv().is_ok() as usize;
    drop(first_rx);
    let mut second_rx = second.receiver.lock().await;
    let second_taken = second_rx.try_recv().is_ok() as usize + second_rx.try_recv().is_ok() as usize;
    drop(second_rx);
    assert_eq!(first_taken + second_taken, 2, "both tasks were queued");
    assert!(first_taken == 0 || second_taken == 0, "the worker of an object is chosen from its bucket and name, not at random");
    pool.ctx.cancel();
}

#[tokio::test]
async fn a_heal_or_an_existing_object_takes_a_worker_that_is_free() {
    let pool = pool("auto", 4, 1);
    let worker = idle_queue(&pool, false);
    for op_type in [replication::HEAL_REPLICATION_TYPE, replication::EXISTING_OBJECT_REPLICATION_TYPE] {
        pool.queue_replica_task(ReplicateObjectInfo { op_type, ..object_task("bucket", "object", 10) });
        let taken = worker.receiver.lock().await.recv().await.expect("a free worker takes the task of a heal");
        let taken = taken.as_any().downcast_ref::<ReplicateObjectInfo>().unwrap();
        assert_eq!(taken.op_type, op_type);
    }
    assert!(pool.mrf_replica.receiver.lock().await.try_recv().is_err(), "the queue of the failed objects is only the fallback of a heal");
    pool.ctx.cancel();
}

#[tokio::test]
async fn a_heal_task_a_full_worker_queue_cannot_take_goes_to_the_failed_objects() {
    let pool = pool("auto", 4, 1);
    let worker = idle_queue(&pool, false);
    fill(&worker, "filler");
    pool.queue_replica_task(ReplicateObjectInfo { op_type: replication::HEAL_REPLICATION_TYPE, ..object_task("bucket", "object", 10) });
    let taken = pool.mrf_replica.receiver.lock().await.recv().await.expect("the queue of the failed objects takes what a full worker queue could not");
    assert_eq!(taken.as_any().downcast_ref::<ReplicateObjectInfo>().unwrap().name, "object");
    pool.ctx.cancel();
}

#[tokio::test]
async fn an_object_no_worker_can_take_goes_to_the_backlog_and_grows_an_automatic_pool() {
    let pool = pool("auto", 4, 1);
    let worker = idle_queue(&pool, false);
    fill(&worker, "filler");
    pool.queue_replica_task(object_task("bucket", "year/report.csv", 10));

    let entry = pool.mrf_save.receiver.lock().await.recv().await.expect("the object that could not be queued is saved as a failure of this node");
    assert_eq!((entry.bucket.as_str(), entry.object.as_str(), entry.version_id.as_str()), ("bucket", "year/report.csv", VERSION));
    assert_eq!(pool.workers.read().len(), 2, "the automatic priority adds a worker when a queue is full");
    assert_eq!(pool.mrf_worker_size.load(Ordering::SeqCst), 1, "and one worker of the failed objects");
    pool.ctx.cancel();
}

#[tokio::test]
async fn a_priority_that_keeps_the_workers_as_they_are_only_warns_about_the_traffic() {
    for priority in ["fast", "slow"] {
        let pool = pool(priority, 4, 1);
        let worker = idle_queue(&pool, false);
        fill(&worker, "filler");
        pool.queue_replica_task(object_task("bucket", "year/report.csv", 10));
        assert_eq!(pool.workers.read().len(), 1, "{priority} replication does not add workers");
        assert_eq!(pool.mrf_worker_size.load(Ordering::SeqCst), 0, "{priority} replication does not add workers of the failed objects");
        assert!(pool.mrf_save.receiver.lock().await.try_recv().is_ok(), "{priority} still keeps the object in the backlog");
        pool.ctx.cancel();
    }
}

#[tokio::test]
async fn a_large_object_reaches_a_large_worker() {
    let pool = pool("auto", 4, 3);
    let large = SharedQueue::new(2);
    pool.lrgworkers.write().push(large.sender.clone());
    pool.queue_replica_task(object_task("bucket", "big.bin", MIN_LARGE_OBJ_SIZE));
    let taken = large.receiver.lock().await.recv().await.expect("an object of the large size goes to the static large workers");
    let taken = taken.as_any().downcast_ref::<ReplicateObjectInfo>().unwrap();
    assert_eq!(taken.name, "big.bin");
    assert!(pool.workers.read().is_empty(), "the regular workers are not involved");
    pool.ctx.cancel();
}

#[tokio::test]
async fn a_large_object_no_large_worker_can_take_goes_to_the_backlog_and_adds_a_large_worker() {
    let pool = pool("auto", 4, 3);
    let large = idle_queue(&pool, true);
    fill(&large, "filler");
    pool.queue_replica_task(object_task("bucket", "big.bin", MIN_LARGE_OBJ_SIZE));

    let entry = pool.mrf_save.receiver.lock().await.recv().await.expect("the large object that could not be queued is saved");
    assert_eq!(entry.object, "big.bin");
    assert_eq!(pool.lrgworkers.read().len(), 2, "the pool adds a large worker while it is below its maximum");
    pool.ctx.cancel();
}

#[tokio::test]
async fn a_pool_that_is_stopping_queues_nothing_anymore() {
    let pool = pool("auto", 4, 3);
    let worker = SharedQueue::new(4);
    let large = SharedQueue::new(4);
    pool.workers.write().push(worker.sender.clone());
    pool.lrgworkers.write().push(large.sender.clone());
    pool.ctx.cancel();

    pool.queue_replica_task(object_task("bucket", "object", 10));
    pool.queue_replica_task(ReplicateObjectInfo { op_type: replication::HEAL_REPLICATION_TYPE, ..object_task("bucket", "object", 10) });
    pool.queue_large_replica_task(object_task("bucket", "big.bin", MIN_LARGE_OBJ_SIZE));
    pool.queue_replica_delete_task(delete_task("bucket"));
    assert!(worker.receiver.lock().await.try_recv().is_err());
    assert!(large.receiver.lock().await.try_recv().is_err());
    assert!(pool.mrf_replica.receiver.lock().await.try_recv().is_err());
    assert!(pool.mrf_save.receiver.lock().await.try_recv().is_err(), "a pool that is stopping does not even keep the delete it could not queue for a later retry");
}

#[tokio::test]
async fn a_pool_that_already_runs_the_workers_it_is_allowed_adds_none_when_a_queue_is_full() {
    let pool = pool("auto", 1, 1);
    let worker = idle_queue(&pool, false);
    let large = idle_queue(&pool, true);
    pool.active_workers.store(1, Ordering::SeqCst);
    pool.active_mrf_workers.store(1, Ordering::SeqCst);
    pool.active_lrg_workers.store(1, Ordering::SeqCst);
    fill(&worker, "filler");
    fill(&large, "filler");

    pool.queue_replica_task(object_task("bucket", "year/report.csv", 10));
    assert_eq!(pool.workers.read().len(), 1, "a pool that already runs every worker the node allows it keeps that number when a queue is full");
    assert_eq!(pool.mrf_worker_size.load(Ordering::SeqCst), 0, "and takes on no worker for the failed objects either");

    pool.queue_replica_task(object_task("bucket", "big.bin", MIN_LARGE_OBJ_SIZE));
    assert_eq!(pool.lrgworkers.read().len(), 1, "the same holds for the large workers of the pool");
    pool.ctx.cancel();
}

#[tokio::test]
async fn a_delete_reaches_a_worker_and_a_delete_without_one_is_retried_through_the_backlog() {
    let pool = pool("auto", 4, 1);
    let worker = idle_queue(&pool, false);
    pool.queue_replica_delete_task(delete_task("bucket"));
    let taken = worker.receiver.lock().await.recv().await.expect("the delete went to a worker");
    assert!(taken.as_any().downcast_ref::<DeletedObjectReplicationInfo>().is_some());

    fill(&worker, "filler");
    pool.queue_replica_delete_task(delete_task("bucket"));
    let entry = pool.mrf_save.receiver.lock().await.recv().await.expect("a delete no worker took is saved for a later retry");
    assert_eq!(entry.retry_count, 1, "the retry of the delete is counted once");
    assert_eq!(pool.workers.read().len(), 2, "the pool grew by a worker for the deletes it cannot follow");
    pool.ctx.cancel();
}

#[tokio::test]
async fn a_delete_of_a_pool_without_workers_is_saved_for_a_retry() {
    let pool = pool("auto", 4, 1);
    pool.queue_replica_delete_task(delete_task("bucket"));
    let entry = pool.mrf_save.receiver.lock().await.recv().await.expect("the delete of an empty pool is not lost");
    assert_eq!(entry.object, "year/report.csv");
    pool.ctx.cancel();
}

#[tokio::test]
async fn the_automatic_priority_grows_the_workers_only_up_to_the_default_of_the_node() {
    let pool = pool("auto", 100, 1);
    {
        let mut workers = pool.workers.write();
        for _ in 0..WORKER_AUTO_DEFAULT {
            let queue = SharedQueue::new(1);
            workers.push(queue.sender.clone());
        }
    }
    pool.mrf_worker_size.store(MRF_WORKER_AUTO_DEFAULT, Ordering::SeqCst);
    assert_eq!(pool.workers_of_priority("auto", 100), (WORKER_AUTO_DEFAULT, MRF_WORKER_AUTO_DEFAULT), "a pool that already runs the default number of workers of the node does not grow them further");
    pool.ctx.cancel();
}

#[tokio::test]
async fn the_node_lets_go_the_workers_of_the_failed_objects_it_no_longer_needs() {
    let pool = pool("fast", 4, 1);
    pool.resize_failed_workers(2);
    assert_eq!(pool.mrf_worker_size.load(Ordering::SeqCst), 2, "the node takes on two workers for the objects that failed");
    pool.resize_failed_workers(0);
    assert_eq!(pool.mrf_worker_size.load(Ordering::SeqCst), 0, "and lets both of them go when it no longer needs them");
    pool.ctx.cancel();
}

#[tokio::test]
async fn shrinking_the_workers_of_the_failed_objects_tells_the_surplus_of_them_to_stop() {
    let pool = pool("auto", 4, 1);
    pool.resize_failed_workers(1);
    assert_eq!(pool.mrf_worker_size.load(Ordering::SeqCst), 1, "the pool counts one worker of the failed objects");
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    assert!(pool.mrf_replica.receiver.try_lock().is_err(), "the worker the pool started has taken the queue of the failed objects");

    pool.resize_failed_workers(0);
    assert_eq!(pool.mrf_worker_size.load(Ordering::SeqCst), 0, "the node asked for no worker of the failed objects");
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    assert!(pool.mrf_replica.receiver.try_lock().is_ok(), "the surplus worker took the order to stop and let the queue of the failed objects go");
    pool.ctx.cancel();
}
