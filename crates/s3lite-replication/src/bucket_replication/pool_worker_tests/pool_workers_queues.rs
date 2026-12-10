use super::*;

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
