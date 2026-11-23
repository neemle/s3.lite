//! What the replication pool does with the failed objects when the server stops. The test ends the context of the whole
//! process, so it has a binary of its own, and one test only: the bed (a real object layer on temporary drives and a scripted
//! remote S3) is the one of `tests/it`, without its tests.
#[allow(dead_code, unused_imports)]
#[path = "../it/prelude.rs"]
mod prelude;
#[allow(dead_code, unused_imports)]
#[path = "../it/remote_s3.rs"]
mod remote_s3;
#[allow(dead_code, unused_imports)]
#[path = "../it/support.rs"]
mod support;

use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::arn;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_notify::internal::event::target;
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::{ActiveWorkerStatUpdate, ReplicationStateSlots};
use s3lite_replication::bucket_replication::{
    DeletedObjectReplicationInfo, MustReplicateOptions, ReplicationPool,
    ReplicationWorkerOperation, must_replicate, schedule_replication, schedule_replication_delete,
};
use s3lite_replication::replication_ports::ReplicationSlots;
use s3lite_service_core::cmd::{BucketConfigUpdates, ObjectIO};
use s3lite_service_core::cmd::hub_ports::{
    NotificationTargets, RemoteTargetAdministration, RemoteTargetCatalog,
    ReplicationNodeQueueStats, ReplicationStatsUpdates,
};
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::cmd::{ObjectInfo, ReplicateObjectInfo};
use s3lite_types::reloc::replication::{MIN_LARGE_OBJ_SIZE, ReplicateDecision};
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
use crate::remote_s3::RemoteS3;
use crate::support::TestServer;
use s3lite_admin_types as admin_types;
use s3lite_services::internal::bucket::replication as bucket_replication;
use std::time::Duration;
use tokio::sync::mpsc::channel;

const SOURCE: &str = "src";
const TARGET: &str = "dst";

const VERSIONING_ENABLED: &str = "<VersioningConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Status>Enabled</Status></VersioningConfiguration>";

fn replication_config(arn: &str) -> String {
    format!(
        "<ReplicationConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Role>{arn}</Role><Rule><ID>all</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><DeleteReplication><Status>Enabled</Status></DeleteReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>{arn}</Bucket></Destination><SourceSelectionCriteria><ReplicaModifications><Status>Enabled</Status></ReplicaModifications></SourceSelectionCriteria><ExistingObjectReplication><Status>Enabled</Status></ExistingObjectReplication></Rule></ReplicationConfiguration>"
    )
}

/// A versioned source bucket whose rule replicates everything to the remote bucket.
async fn replicated_bucket(tag: &str) -> (TestServer, RemoteS3) {
    let server = TestServer::start(tag).await;
    server.make_bucket(SOURCE).await;
    let remote = RemoteS3::start(TARGET).await;
    let ctx = Ctx::background();
    let metadata = server.app.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
    metadata.update(&ctx, SOURCE, "versioning.xml", VERSIONING_ENABLED.as_bytes().to_vec()).await.expect("versioning");
    let mut target = admin_types::BucketTarget {
        source_bucket: SOURCE.to_string(),
        endpoint: remote.endpoint(),
        credentials: admin_types::Credentials { access_key: "remote-access".to_string(), secret_key: "remote-secret".to_string(), ..Default::default() },
        target_bucket: TARGET.to_string(),
        secure: false,
        type_: admin_types::REPLICATION_SERVICE,
        region: "us-east-1".to_string(),
        ..Default::default()
    };
    let targets = server.app.repl.targets();
    let (arn, _) = targets.get_remote_arn(SOURCE, Some(&target), "deployment");
    target.arn = arn.clone();
    targets.set_target(&ctx, SOURCE, &target, false).await.expect("the remote bucket is reachable and versioned");
    metadata.update(&ctx, SOURCE, "replication.xml", replication_config(&arn).into_bytes()).await.expect("replication config");
    (server, remote)
}

type Task = Box<dyn ReplicationWorkerOperation>;

/// The only worker of the pool has a full queue, so the object that is scheduled is handed to the list of the failed objects.
async fn overflow_the_queue(server: &TestServer, pool: &ReplicationPool) {
    let info = server.put_object(SOURCE, "overflow", b"data").await;
    let (worker, _tasks) = channel::<Task>(1);
    assert!(worker.try_send(Box::new(ReplicateObjectInfo::default())).is_ok(), "the queue takes one task");
    *pool.workers.write() = vec![worker];
    let options = MustReplicateOptions { op_type: bucket_replication::OBJECT_REPLICATION_TYPE, ..Default::default() };
    let decision = must_replicate(server.app, &Ctx::background(), SOURCE, "overflow", options).await;
    assert!(decision.replicate_any(), "the rule selects the object");
    schedule_replication(server.app, &Ctx::background(), info, decision, bucket_replication::OBJECT_REPLICATION_TYPE).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
}

/// A pool whose context is done queues nothing: not an object, not a large one, not a delete.
async fn assert_nothing_is_queued(server: &TestServer, pool: &ReplicationPool) {
    let (ordinary, mut ordinary_tasks) = channel::<Task>(4);
    let (large, mut large_tasks) = channel::<Task>(4);
    *pool.workers.write() = vec![ordinary];
    *pool.lrgworkers.write() = vec![large];
    let info = ObjectInfo { bucket: SOURCE.to_string(), name: "late".to_string(), mod_time: s3lite_time::Timestamp::now(), ..Default::default() };
    for size in [5, MIN_LARGE_OBJ_SIZE] {
        schedule_replication(server.app, &Ctx::background(), ObjectInfo { size, ..info.clone() }, ReplicateDecision::default(), bucket_replication::OBJECT_REPLICATION_TYPE).await;
    }
    let deletion = DeletedObjectReplicationInfo { bucket: SOURCE.to_string(), deleted_object: DeletedObject { object_name: "late".to_string(), delete_marker: true, ..Default::default() }, ..Default::default() };
    schedule_replication_delete(&server.app.repl, &Ctx::background(), deletion, server.objects());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(ordinary_tasks.try_recv().is_err() && large_tasks.try_recv().is_err(), "nothing is queued once the pool is stopped");
}

/// The scenario of the test below: the pool is stopped with a failed object in its queue.
async fn stopped_pool_scenario() {
    let (server, _remote) = replicated_bucket("stop-saves-mrf").await;
    let pool = server.app.repl.pool_now().expect("the replication pool");
    overflow_the_queue(&server, &pool).await;
    let failed = || pool.stats.get_node_queue_stats(SOURCE).mrf_stats.last_failed_count;
    assert_eq!(failed(), 0, "the list is kept in memory until it is saved");

    // The save is tried when the context ends. It is best effort: the drives refuse a call of a context that is done, so the
    // file may not be written, but the node counts what it had to save.
    GLOBAL_CONTEXT.cancel();
    for _ in 0..100 {
        if failed() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(failed(), 1, "the one object that did not fit the queue was in the save");
    assert_nothing_is_queued(&server, &pool).await;
}

/// The whole scenario has a bound: a step that does not come back fails the test instead of keeping it from ending.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_that_is_stopped_takes_the_failed_objects_into_the_save_and_no_new_work() {
    tokio::time::timeout(Duration::from_secs(240), stopped_pool_scenario()).await.expect("the scenario did not end in four minutes");
}
