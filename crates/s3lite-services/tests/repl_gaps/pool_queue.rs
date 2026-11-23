//! The queues of the replication pool: where an object or a delete goes, what happens when the queue is full, and the
//! replication that is not queued at all. The workers of the pool are replaced by channels the test reads.
use crate::bed::{decision_for, pool_of, target_system};
use s3lite_batch::batch_policy_port::BatchPolicySnapshotHandle;
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_crypto::internal::crypto::Type;
use s3lite_ctx::Ctx;
use s3lite_iam::IamStoreSlots;
use s3lite_ilm::ExpiryOp;
use s3lite_notify::internal::event::target;
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::bucket_replication::{
    DeletedObjectReplicationInfo, ReplicationWorkerOperation, schedule_replication,
    schedule_replication_delete,
};
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{AppState, ObjectIO};
use s3lite_service_core::cmd::hub_ports::{RemoteTargetAdministration, RemoteTargetCatalog, ReplicationNodeQueueStats};
use s3lite_types::cmd::{HTTPRangeSpecMethods, ObjectInfo, ReplicateObjectInfo};
use s3lite_types::reloc::replication::{MIN_LARGE_OBJ_SIZE, ReplicationState};
use s3lite_types::reloc::usage::DeletedObject;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use crate::replication::{Replication, SOURCE};
use s3lite_services::internal::bucket::replication as bucket_replication;
use s3lite_services::internal::crypto;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::sync::mpsc::{Receiver, Sender, channel};

type Task = Box<dyn ReplicationWorkerOperation>;

fn queue(capacity: usize) -> (Sender<Task>, Receiver<Task>) {
    channel(capacity)
}

/// A task that fills a queue.
fn filler() -> Task {
    Box::new(ReplicateObjectInfo { name: "filler".to_string(), bucket: SOURCE.to_string(), ..Default::default() })
}

async fn next(receiver: &mut Receiver<Task>) -> Task {
    tokio::time::timeout(Duration::from_secs(5), receiver.recv()).await.expect("a task is queued").expect("the queue is open")
}

fn object_of(task: &Task) -> ReplicateObjectInfo {
    task.as_any().downcast_ref::<ReplicateObjectInfo>().expect("an object task").clone()
}

fn source_info(replication: &Replication, name: &str, size: i64) -> ObjectInfo {
    ObjectInfo {
        bucket: SOURCE.to_string(),
        name: name.to_string(),
        version_id: "00000000-0000-4000-8000-0000000000aa".to_string(),
        e_tag: "etag".to_string(),
        size,
        mod_time: s3lite_time::Timestamp::now(),
        replication_status_internal: format!("{}=PENDING;", replication.arn),
        user_tags: "a=b".to_string(),
        ..Default::default()
    }
}

fn deletion(name: &str, retry_count: i32) -> DeletedObjectReplicationInfo {
    DeletedObjectReplicationInfo {
        deleted_object: DeletedObject { object_name: name.to_string(), delete_marker: true, replication_state: ReplicationState { targets: std::collections::HashMap::from([("arn:replication::target:dst".to_string(), bucket_replication::PENDING.clone())]), ..Default::default() }, ..Default::default() },
        bucket: SOURCE.to_string(),
        op_type: bucket_replication::DELETE_REPLICATION_TYPE,
        retry_count,
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_goes_to_the_queue_of_a_worker_with_what_the_replication_of_it_needs() {
    let replication = Replication::start("queue-object").await;
    let (app, pool) = (replication.server.app, pool_of(&replication.server));
    let (worker, mut tasks) = queue(4);
    *pool.workers.write() = vec![worker];

    let mut info = source_info(&replication, "queued/object", 5);
    info.user_defined.insert(format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICATION_TIMESTAMP}"), "2024-01-02T03:04:05.000000006Z".to_string());
    let decision = decision_for(&replication.server, "queued/object").await;
    let decided = decision.string();
    schedule_replication(app, &Ctx::background(), info.clone(), decision, bucket_replication::OBJECT_REPLICATION_TYPE).await;

    let queued = object_of(&next(&mut tasks).await);
    assert_eq!((queued.bucket.as_str(), queued.name.as_str(), queued.version_id.as_str()), (SOURCE, "queued/object", info.version_id.as_str()));
    assert_eq!((queued.size, queued.actual_size, queued.e_tag.as_str(), queued.user_tags.as_str()), (5, 5, "etag", "a=b"));
    assert_eq!(queued.op_type, bucket_replication::OBJECT_REPLICATION_TYPE);
    assert_eq!(queued.replication_state.replicate_decision_str, decided);
    assert!(queued.dsc.replicate_any());
    assert_eq!(queued.target_statuses.get(&replication.arn), Some(&*bucket_replication::PENDING));
    assert_eq!(queued.replication_timestamp.timestamp(), 1_704_164_645, "the stamp of the last replication is read from the metadata");
    assert!(!queued.ssec && queued.checksum.is_empty());
    assert_eq!(queued.mod_time.timestamp(), info.mod_time.timestamp());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_checksum_of_an_ssec_object_goes_with_the_task_and_that_of_another_object_does_not() {
    let replication = Replication::start("queue-ssec").await;
    let (app, pool) = (replication.server.app, pool_of(&replication.server));
    let (worker, mut tasks) = queue(4);
    *pool.workers.write() = vec![worker];

    let mut sealed = source_info(&replication, "sealed", 5);
    sealed.user_defined.insert(crypto::META_SEALED_KEY_SSEC.to_string(), "c2VhbGVk".to_string());
    sealed.checksum = vec![1, 2, 3];
    let mut plain = source_info(&replication, "plain", 5);
    plain.checksum = vec![4, 5, 6];
    for info in [sealed, plain] {
        let decision = decision_for(&replication.server, &info.name).await;
        schedule_replication(app, &Ctx::background(), info, decision, bucket_replication::OBJECT_REPLICATION_TYPE).await;
    }
    let first = object_of(&next(&mut tasks).await);
    let second = object_of(&next(&mut tasks).await);
    let (sealed, plain) = if first.name == "sealed" { (first, second) } else { (second, first) };
    assert!(sealed.ssec);
    assert_eq!(sealed.checksum, vec![1, 2, 3], "the replica of an SSE-C object is sent with the checksum the source holds");
    assert!(!plain.ssec && plain.checksum.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_and_the_existing_object_replication_are_queued_to_the_worker_too() {
    let replication = Replication::start("queue-heal").await;
    let (app, pool) = (replication.server.app, pool_of(&replication.server));
    let (worker, mut tasks) = queue(4);
    *pool.workers.write() = vec![worker];
    for op_type in [bucket_replication::HEAL_REPLICATION_TYPE, bucket_replication::EXISTING_OBJECT_REPLICATION_TYPE] {
        let decision = decision_for(&replication.server, "healed").await;
        schedule_replication(app, &Ctx::background(), source_info(&replication, "healed", 5), decision, op_type).await;
        assert_eq!(object_of(&next(&mut tasks).await).op_type, op_type);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_with_no_worker_to_take_it_is_dropped_unless_it_is_a_heal() {
    let replication = Replication::start("queue-no-worker").await;
    let (app, pool) = (replication.server.app, pool_of(&replication.server));
    pool.workers.write().clear();
    let decision = decision_for(&replication.server, "object").await;
    schedule_replication(app, &Ctx::background(), source_info(&replication, "object", 5), decision, bucket_replication::OBJECT_REPLICATION_TYPE).await;
    assert!(pool.workers.read().is_empty(), "nothing grew the workers: the task never reached a full queue");

    let decision = decision_for(&replication.server, "object").await;
    schedule_replication(app, &Ctx::background(), source_info(&replication, "object", 5), decision, bucket_replication::HEAL_REPLICATION_TYPE).await;
    assert!(pool.workers.read().is_empty(), "a heal goes to the queue of the failed objects, which needs no worker");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_that_does_not_fit_the_queue_grows_the_workers_when_the_priority_is_auto_and_not_otherwise() {
    let replication = Replication::start("queue-full").await;
    let (app, pool) = (replication.server.app, pool_of(&replication.server));
    let (worker, _tasks) = queue(1);
    assert!(worker.try_send(filler()).is_ok(), "the queue takes one task");
    *pool.workers.write() = vec![worker];
    assert_eq!(*pool.priority.read(), "auto");
    let mrf_workers = pool.mrf_worker_size.load(Ordering::SeqCst);

    let decision = decision_for(&replication.server, "overflow").await;
    schedule_replication(app, &Ctx::background(), source_info(&replication, "overflow", 5), decision, bucket_replication::OBJECT_REPLICATION_TYPE).await;
    assert_eq!(pool.workers.read().len(), 2, "one more worker for the traffic");
    assert_eq!(pool.mrf_worker_size.load(Ordering::SeqCst), mrf_workers + 1, "and one more for the objects that failed");

    for priority in ["fast", "slow"] {
        *pool.priority.write() = priority.to_string();
        let before = pool.mrf_worker_size.load(Ordering::SeqCst);
        let (worker, _tasks) = queue(1);
        assert!(worker.try_send(filler()).is_ok(), "the queue takes one task");
        *pool.workers.write() = vec![worker];
        let decision = decision_for(&replication.server, "overflow").await;
        schedule_replication(app, &Ctx::background(), source_info(&replication, "overflow", 5), decision, bucket_replication::OBJECT_REPLICATION_TYPE).await;
        assert_eq!(pool.workers.read().len(), 1, "the {priority} priority keeps the workers as they are (it only warns)");
        assert_eq!(pool.mrf_worker_size.load(Ordering::SeqCst), before);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_large_object_goes_to_the_static_large_workers_and_a_full_queue_adds_one() {
    let replication = Replication::start("queue-large").await;
    let (app, pool) = (replication.server.app, pool_of(&replication.server));
    let (large, mut tasks) = queue(1);
    *pool.lrgworkers.write() = vec![large.clone()];
    let (ordinary, mut ordinary_tasks) = queue(4);
    *pool.workers.write() = vec![ordinary];

    let decision = decision_for(&replication.server, "large").await;
    schedule_replication(app, &Ctx::background(), source_info(&replication, "large", MIN_LARGE_OBJ_SIZE), decision, bucket_replication::OBJECT_REPLICATION_TYPE).await;
    assert_eq!(object_of(&next(&mut tasks).await).name, "large");
    assert!(ordinary_tasks.try_recv().is_err(), "a large object is not queued to the ordinary workers");

    assert!(large.try_send(filler()).is_ok(), "the queue takes one task");
    let decision = decision_for(&replication.server, "large").await;
    schedule_replication(app, &Ctx::background(), source_info(&replication, "large", MIN_LARGE_OBJ_SIZE), decision, bucket_replication::OBJECT_REPLICATION_TYPE).await;
    assert_eq!(pool.lrgworkers.read().len(), 2, "a full queue of the large objects adds a worker");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_goes_to_the_worker_and_a_full_queue_counts_the_retry_and_drops_what_was_tried_too_often() {
    let replication = Replication::start("queue-delete").await;
    let (app, pool) = (replication.server.app, pool_of(&replication.server));
    let (worker, mut tasks) = queue(1);
    *pool.workers.write() = vec![worker.clone()];

    schedule_replication_delete(&app.repl, &Ctx::background(), deletion("gone", 0), replication.server.objects());
    let queued = next(&mut tasks).await;
    let queued = queued.as_any().downcast_ref::<DeletedObjectReplicationInfo>().expect("a delete task");
    assert_eq!((queued.bucket.as_str(), queued.deleted_object.object_name.as_str(), queued.retry_count), (SOURCE, "gone", 0));

    assert!(worker.try_send(filler()).is_ok(), "the queue takes one task");
    let dropped = pool.stats.get_node_queue_stats(SOURCE).mrf_stats.total_dropped_count;
    let mrf_workers = pool.mrf_worker_size.load(Ordering::SeqCst);
    schedule_replication_delete(&app.repl, &Ctx::background(), deletion("gone", 3), replication.server.objects());
    assert_eq!(pool.stats.get_node_queue_stats(SOURCE).mrf_stats.total_dropped_count, dropped + 1, "a delete that was retried past the limit is left to the scanner");
    assert_eq!(pool.workers.read().len(), 2, "the workers of the deletes grow with the full queue");
    assert_eq!(pool.mrf_worker_size.load(Ordering::SeqCst), mrf_workers, "the workers of the failed objects do not");

    pool.workers.write().clear();
    schedule_replication_delete(&app.repl, &Ctx::background(), deletion("gone", 0), replication.server.objects());
    assert_eq!(pool.workers.read().len(), 1, "a delete with no worker to take it starts one");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_delete_of_a_server_without_the_pool_and_the_statistics_is_not_queued() {
    let replication = Replication::start("queue-no-pool").await;
    let bare: &'static AppState = Box::leak(Box::new(AppState::new()));
    assert!(bare.repl.replication_pool.get_non_blocking().is_none() && bare.repl.replication_stats.clone().is_none());
    schedule_replication_delete(&bare.repl, &Ctx::background(), deletion("gone", 0), replication.server.objects());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_synchronous_target_has_the_object_when_the_put_is_answered() {
    let replication = Replication::start("queue-sync").await;
    let (ctx, server) = (Ctx::background(), &replication.server);
    let system = target_system(server);
    let mut target = system.get_remote_bucket_target_by_arn(&ctx, SOURCE, &replication.arn);
    target.replication_sync = true;
    system.set_target(&ctx, SOURCE, &target, true).await.expect("update the target");

    let stored = server.put_object(SOURCE, "sync-object", b"synchronous data").await;
    let decision = decision_for(server, "sync-object").await;
    assert!(decision.synchronous(), "the target asks for synchronous replication");
    schedule_replication(server.app, &ctx, stored, decision, bucket_replication::OBJECT_REPLICATION_TYPE).await;
    assert_eq!(replication.remote.latest("sync-object").expect("the replica is there when the call returns").data, b"synchronous data");
    replication.wait_for_status("sync-object", "COMPLETED").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_workers_are_not_grown_past_the_maximum_the_priority_allows() {
    let replication = Replication::start("queue-at-maximum").await;
    let (app, pool) = (replication.server.app, pool_of(&replication.server));
    pool.max_workers.store(0, Ordering::SeqCst);
    pool.max_l_workers.store(0, Ordering::SeqCst);
    let (worker, _tasks) = queue(1);
    assert!(worker.try_send(filler()).is_ok(), "the queue takes one task");
    let (large, _large_tasks) = queue(1);
    assert!(large.try_send(filler()).is_ok(), "the queue takes one task");
    *pool.workers.write() = vec![worker];
    *pool.lrgworkers.write() = vec![large];
    let mrf_workers = pool.mrf_worker_size.load(Ordering::SeqCst);

    for size in [5, MIN_LARGE_OBJ_SIZE] {
        let decision = decision_for(&replication.server, "overflow").await;
        schedule_replication(app, &Ctx::background(), source_info(&replication, "overflow", size), decision, bucket_replication::OBJECT_REPLICATION_TYPE).await;
    }
    schedule_replication_delete(&app.repl, &Ctx::background(), deletion("gone", 0), replication.server.objects());
    assert_eq!((pool.workers.read().len(), pool.lrgworkers.read().len()), (1, 1), "a full queue does not start a worker beyond the maximum");
    assert_eq!(pool.mrf_worker_size.load(Ordering::SeqCst), mrf_workers);
}
