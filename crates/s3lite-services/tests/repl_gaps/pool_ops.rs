//! The workers of the replication pool and its list of failed objects: a task the worker does not know, a delete in the queue of
//! the large workers, the sizes of the pools, and a pool of its own that is stopped while the list of failed objects is in use.
use crate::bed::pool_of;
use crate::object_run::{DATA, run, task_of};
use crate::prelude::*;
use crate::replication::{Replication, SOURCE, eventually};
use s3lite_services::internal::bucket::replication as bucket_replication;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// A task no worker knows, which tells when the worker has dropped it.
struct Unknown(Arc<AtomicBool>);

impl ReplicationWorkerOperation for Unknown {
    fn to_mrf_entry(&self) -> MRFReplicateEntry {
        MRFReplicateEntry::default()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl Drop for Unknown {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

fn unknown() -> (Box<dyn ReplicationWorkerOperation>, Arc<AtomicBool>) {
    let done = Arc::new(AtomicBool::new(false));
    (Box::new(Unknown(done.clone())), done)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_the_worker_does_not_know_is_logged_and_dropped_by_every_kind_of_worker() {
    let replication = Replication::start("pool-unknown-task").await;
    let pool = pool_of(&replication.server);
    let ordinary = pool.workers.read()[0].clone();
    let (task, done) = unknown();
    ordinary.send(task).await.expect("the worker takes it");
    eventually("the ordinary worker took the task", || done.load(Ordering::SeqCst)).await;

    let (task, done) = unknown();
    pool.mrf_replica.sender.send(task).await.expect("the worker of the failed objects takes it");
    eventually("the worker of the failed objects took the task", || done.load(Ordering::SeqCst)).await;

    // a delete in the queue of the only large worker is not counted in the queue statistics
    pool.resize_lrg_workers(1, 0);
    let large = pool.lrgworkers.read()[0].clone();
    let deletion = DeletedObjectReplicationInfo { bucket: "no-such-bucket".to_string(), deleted_object: DeletedObject { object_name: "obj".to_string(), delete_marker: true, ..Default::default() }, ..Default::default() };
    large.send(Box::new(deletion)).await.expect("the large worker takes it");
    let (task, done) = unknown();
    large.send(task).await.expect("the large worker takes it");
    eventually("the large worker went through its queue", || done.load(Ordering::SeqCst)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sizes_of_the_pools_change_only_when_they_are_asked_for_something_else_than_they_are() {
    let replication = Replication::start("pool-sizes").await;
    let pool = pool_of(&replication.server);
    let before = pool.workers.read().len();
    pool.resize_workers(5, before + 1);
    assert_eq!(pool.workers.read().len(), before, "the count of the caller is not the one of the pool");
    pool.resize_workers(0, 0);
    assert_eq!(pool.workers.read().len(), before, "a pool is never emptied");

    // with the automatic priority a pool grows by one worker from the size it has
    pool.resize_workers(3, 0);
    pool.resize_failed_workers(1);
    pool.resize_worker_priority("auto", 0, 0);
    assert_eq!(pool.workers.read().len(), 4);
    assert_eq!(pool.mrf_worker_size.load(Ordering::SeqCst), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_target_that_is_gone_is_marked_offline_by_the_replication_that_met_it() {
    let replication = Replication::start("pool-target-gone").await;
    let stored = replication.server.put_object(SOURCE, "gone", DATA).await;
    let url = replication.server.app.repl.targets().get_remote_target_client(SOURCE, &replication.arn).expect("the target client").endpoint_url();
    let Replication { server, remote, arn } = replication;
    drop(remote);
    let replication = Replication { server, remote: crate::remote_s3::RemoteS3::start("unused").await, arn };
    let infos = run(&replication, task_of(&stored, bucket_replication::OBJECT_REPLICATION_TYPE)).await;
    assert_eq!(infos.targets[0].replication_status, *bucket_replication::FAILED);
    assert!(replication.server.app.repl.bucket_target_sys.is_offline(&url));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_rules_of_a_bucket_are_asked_for_the_deletes_of_a_request() {
    let replication = Replication::start("pool-has-rules").await;
    let (app, ctx) = (replication.server.app, Ctx::background());
    let object = ObjectToDelete { object_v: ObjectV { object_name: "obj".to_string(), ..Default::default() }, ..Default::default() };
    replication.server.make_bucket("plain").await;
    assert!(has_replication_rules(&app.buckets, &ctx, SOURCE, &[object.clone()]).await);
    assert!(!has_replication_rules(&app.buckets, &ctx, SOURCE, &[]).await);
    assert!(!has_replication_rules(&app.buckets, &ctx, "plain", &[object.clone()]).await, "a bucket without a configuration");
    let stored = replication.server.put_object(SOURCE, "obj", DATA).await;
    *app.infra.objects.write() = None;
    let options = MustReplicateOptions { op_type: bucket_replication::OBJECT_REPLICATION_TYPE, ..Default::default() };
    assert!(!must_replicate(app, &ctx, SOURCE, &stored.name, options).await.replicate_any(), "no object layer, no decision");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_that_is_stopped_takes_no_more_failed_objects_and_counts_the_ones_it_refuses() {
    let replication = Replication::start("pool-own-stop").await;
    let (app, objects) = (replication.server.app, replication.server.objects());
    let ctx = Ctx::background().child();
    let stats = new_replication_stats(app, &ctx, objects.clone());
    let pool = new_replication_pool(ctx.clone(), objects, ReplicationPoolOpts::default(), stats, app);
    let entry = |name: &str| MRFReplicateEntry { bucket: SOURCE.to_string(), object: name.to_string(), version_id: format!("{name}-version"), sz: 3, retry_count: 1 };
    let dropped = || pool.stats.mrf_stats.total_dropped_count.load(Ordering::SeqCst);

    // two failed objects fill the list: they are saved at once and the node counts them
    pool.mrf_max_entries.store(2, Ordering::SeqCst);
    pool.queue_mrf_save(entry("first"));
    pool.queue_mrf_save(entry("second"));
    eventually("the list was saved", || pool.stats.mrf_stats.last_failed_count.load(Ordering::SeqCst) == 2).await;
    pool.save_mrf_entries(&ctx, &HashMap::new()).await;
    assert_eq!(pool.stats.mrf_stats.last_failed_count.load(Ordering::SeqCst), 0, "an empty list is not saved");

    // a stop closes the queue of the list; what comes later is refused, once with the stop signal still to be read
    ctx.cancel();
    eventually("the queue of the list is closed", || pool.mrf_save.sender.is_closed()).await;
    {
        let _reading = pool.mrf_stop.receiver.lock().await;
        pool.queue_mrf_save(entry("held"));
    }
    assert_eq!(dropped(), 1, "the signal could not be read and the queue is closed");
    pool.queue_mrf_save(entry("signalled"));
    assert_eq!(dropped(), 1, "the stop signal is taken first");
    pool.queue_mrf_save(entry("refused"));
    assert_eq!(dropped(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_routine_of_the_failed_objects_ends_when_nobody_can_send_it_an_entry() {
    let replication = Replication::start("pool-own-closed").await;
    let (app, objects) = (replication.server.app, replication.server.objects());
    let ctx = Ctx::background().child();
    let stats = new_replication_stats(app, &ctx, objects.clone());
    let pool = new_replication_pool(ctx.clone(), objects, ReplicationPoolOpts::default(), stats, app);
    pool.mrf_save.receiver.lock().await.close();
    eventually("the queue of the list is closed", || pool.mrf_save.sender.is_closed()).await;
    pool.queue_mrf_save(MRFReplicateEntry { bucket: SOURCE.to_string(), object: "late".to_string(), ..Default::default() });
    assert_eq!(pool.stats.mrf_stats.total_dropped_count.load(Ordering::SeqCst), 1);
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_target_that_is_down_is_marked_offline_once() {
    let replication = Replication::start("pool-mark-offline").await;
    let app = replication.server.app;
    let client = app.repl.targets().get_remote_target_client(SOURCE, &replication.arn).expect("the target client");
    let url = client.endpoint_url();
    replication.remote.state.lock().health_status = 503;
    eventually("the target is marked offline", || {
        mark_offline_when_down(&app.repl, &client, &anyhow::anyhow!("connection refused"));
        app.repl.bucket_target_sys.is_offline(&url)
    }).await;
    mark_offline_when_down(&app.repl, &client, &anyhow::anyhow!("connection refused"));
    mark_offline_when_down(&app.repl, &client, &anyhow::anyhow!("access denied"));
}
