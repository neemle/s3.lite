//! The expiry side of the lifecycle: the traces of ILM operations, the workers that expire objects, versions, free versions
//! and remote tier objects, and the immediate transition of an uploaded object.
use anyhow::anyhow;
use crate::common::{BUCKET, ctx, lifecycle_document, metadata_sys, server_with_bucket};
use s3lite_batch::batch_policy_port::BatchPolicySnapshotHandle;
use s3lite_config::internal::config;
use s3lite_crypto::internal::crypto::Type;
use s3lite_iam::{AuthPorts, IamStoreSlots};
use s3lite_ilm::{
    AuditTierOp, ExpiryOp, ExpiryState, ExpiryStats, ExpiryTask, FreeVersionTask,
    NoncurrentVersionsTask, gen_transition_obj_name,
};
use s3lite_ilm::bucket_lifecycle::{enqueue_transition_immediate, init_background_expiry, new_expiry_state};
use s3lite_ilm::ilm_ports::IlmSlots;
use s3lite_kernel::domain::kernel::workers;
use s3lite_notify::internal::event::target;
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_replication::bucket_replication::ReplicationWorkerOperation;
use s3lite_service_core::cmd::{
    BUCKET_LIFECYCLE_CONFIG, BucketConfigRules, BucketConfigUpdates, BucketEncryptionQueries,
    BucketMetadataStore, BucketObjectLockQueries, BucketPolicyQueries, BucketQuotaQueries,
    BucketVersioningQueries, condition,
};
use s3lite_service_core::cmd::hub_ports::{
    Jentry, LifecycleSysHandle, ReplicationStatsReports, ReplicationStatsUpdates,
    TransitionStateHandle,
};
use s3lite_service_core::internal::event;
use s3lite_types::cmd::{HTTPRangeSpecMethods, ObjectInfo, TransitionedObject, is_zero_i64};
use s3lite_types::reloc::ilm::{LC_EVENT_SRC_S3_PUT_OBJECT, LC_EVENT_SRC_SCANNER};
use s3lite_types::reloc::usage::{ObjectToDelete, ObjectV};
use s3lite_xl_storage::host::XlStorageHost;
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
use s3lite_services::internal::bucket::lifecycle;
use s3lite_testkit::services_server::TestServer;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

fn rule_expiring_after_a_day() -> String {
    format!(r#"<LifecycleConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Rule><ID>expire</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Expiration><Days>1</Days></Expiration></Rule></LifecycleConfiguration>"#)
}

fn rule_transitioning_at_once() -> String {
    format!(r#"<LifecycleConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Rule><ID>cold</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Transition><Days>0</Days><StorageClass>WARM</StorageClass></Transition></Rule></LifecycleConfiguration>"#)
}

fn old_options() -> ObjectOptions {
    ObjectOptions { m_time: Timestamp::from_unix(946_684_800, 0).unwrap(), ..Default::default() }
}

async fn expired_object(server: &TestServer, name: &str) -> (ObjectInfo, lifecycle::Event) {
    server.put_object_with(BUCKET, name, b"old data", old_options()).await;
    let info = server.objects().get_object_info(&ctx(), BUCKET, name, ObjectOptions::default()).await.unwrap();
    let (config, _) = metadata_sys(server).get_lifecycle_config(BUCKET).await.unwrap();
    let event = config.evaluate(&info.to_lifecycle_opts());
    assert_eq!(event.action, lifecycle::DELETE_ACTION, "the object is old enough to expire");
    (info, event)
}

async fn gone(server: &TestServer, name: &str) -> bool {
    let outcome = server.objects().get_object_info(&ctx(), BUCKET, name, ObjectOptions::default()).await;
    matches!(outcome, Err(ref error) if s3lite_errkit::find::<_, ObjectNotFound>(error).is_some())
}

async fn eventually(what: &str, mut condition: impl AsyncFnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(60), async {
        while !condition().await {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{what}"));
}

fn state_of(server: &TestServer, workers: i32) -> Arc<ExpiryState> {
    new_expiry_state(ctx().child(), server.objects(), workers, server.app)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_lifecycle_of_a_bucket_is_read_back_and_traces_its_operations_to_subscribers() {
    let server = server_with_bucket("lcx-trace").await;
    let sys = server.app.ilm.lifecycle_sys();
    assert!(sys.get_value(BUCKET).await.is_err());
    metadata_sys(&server).update(&ctx(), BUCKET, BUCKET_LIFECYCLE_CONFIG, lifecycle_document().into_bytes()).await.unwrap();
    assert_eq!(sys.get_value(BUCKET).await.unwrap().rules.len(), 1);

    let object = ObjectInfo { bucket: BUCKET.into(), name: "key".into(), version_id: "v1".into(), size: 5, ..Default::default() };
    let trace = sys.trace(object.clone());
    trace("ilm:expiry", None, None); // nobody listens yet
    let (sender, mut receiver) = tokio::sync::mpsc::channel(4);
    let stop = tokio_util::sync::CancellationToken::new();
    server.app.tele.trace.subscribe(s3lite_services::admin_types::TRACE_ILM, sender, stop.clone(), None).unwrap();
    *server.app.cells.rt.local_node_name.write() = "node-1".to_string();
    let failure = anyhow!("tier unreachable");
    trace("ilm:transition", Some(HashMap::from([("tier".to_string(), "WARM".to_string())])), Some(&failure));
    let published = receiver.recv().await.unwrap();
    assert_eq!((published.func_name.as_str(), published.path.as_str(), published.node_name.as_str()), ("ilm:transition", "docs/key", "node-1"));
    assert_eq!(published.error, "tier unreachable");
    assert_eq!((published.custom["tier"].as_str(), published.custom["version-id"].as_str()), ("WARM", "v1"));
    assert_eq!(published.bytes, 5);
    trace("ilm:expiry", None, None);
    assert_eq!(receiver.recv().await.unwrap().error, "");
    stop.cancel();
}

#[test]
fn every_kind_of_expiry_task_hashes_to_the_worker_that_owns_its_object() {
    let object = ObjectInfo { bucket: "b".into(), name: "k".into(), transitioned_object: TransitionedObject { tier: "WARM".into(), name: "remote".into(), ..Default::default() }, ..Default::default() };
    let expiry = ExpiryTask { obj_info: object.clone(), ..Default::default() };
    assert_eq!(expiry.op_hash(), ExpiryTask { obj_info: ObjectInfo { bucket: "b".into(), name: "k".into(), ..Default::default() }, ..Default::default() }.op_hash());
    let free = FreeVersionTask { object_info: object };
    assert_ne!(free.op_hash(), expiry.op_hash());
    let entry = Jentry { bucket: "b".into(), object: "k".into(), tier_name: "WARM".into(), remote_object: "r".into(), remote_version_id: "v".into() };
    assert_ne!(entry.op_hash(), expiry.op_hash());
    let versions = NoncurrentVersionsTask { bucket: "b".into(), versions: vec![ObjectToDelete { object_v: ObjectV { object_name: "k".into(), version_id: "v".into() }, ..Default::default() }], events: vec![] };
    assert_eq!(versions.op_hash(), NoncurrentVersionsTask { bucket: "b".into(), versions: versions.versions.clone(), events: vec![lifecycle::Event::default()] }.op_hash());
    assert!(free.as_any().downcast_ref::<FreeVersionTask>().is_some() && entry.as_any().downcast_ref::<Jentry>().is_some());
    assert!(versions.as_any().downcast_ref::<NoncurrentVersionsTask>().is_some() && expiry.as_any().downcast_ref::<ExpiryTask>().is_some());
}

#[test]
fn the_counters_of_the_expiry_read_what_the_workers_wrote() {
    let stats = ExpiryStats::default();
    stats.missed_expiry_tasks.store(1, std::sync::atomic::Ordering::SeqCst);
    stats.missed_free_vers_tasks.store(2, std::sync::atomic::Ordering::SeqCst);
    stats.missed_tier_journal_tasks.store(3, std::sync::atomic::Ordering::SeqCst);
    stats.workers.store(4, std::sync::atomic::Ordering::SeqCst);
    assert_eq!((stats.missed_tasks(), stats.missed_free_vers_tasks(), stats.missed_tier_journal_tasks(), stats.num_workers()), (1, 2, 3, 4));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_workers_of_the_expiry_grow_and_shrink_on_request() {
    let server = server_with_bucket("lcx-resize").await;
    let state = state_of(&server, 3);
    assert_eq!(state.stats.num_workers(), 3);
    assert_eq!(state.pending_tasks(), 0);
    state.resize_workers(3);
    assert_eq!(state.stats.num_workers(), 3, "the same size changes nothing");
    state.resize_workers(5);
    assert_eq!(state.stats.num_workers(), 5);
    state.resize_workers(2);
    assert_eq!(state.stats.num_workers(), 2);
    state.resize_workers(-1);
    assert_eq!(state.stats.num_workers(), 2, "a negative size is refused");
    state.resize_workers(0);
    assert_eq!(state.stats.num_workers(), 100, "zero asks for the default");
    assert!(state.get_worker_ch(12345).is_some());
    state.ctx.cancel();
    init_background_expiry(server.app, ctx().child(), server.objects());
    assert!(server.app.ilm.expiry_state_now().is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_that_finds_no_worker_or_a_stopped_one_is_counted_as_missed() {
    let server = server_with_bucket("lcx-missed").await;
    let state = state_of(&server, 1);
    let info = ObjectInfo { bucket: BUCKET.into(), name: "k".into(), ..Default::default() };
    *state.workers.write() = None;
    assert!(state.get_worker_ch(1).is_none());
    assert_eq!(state.pending_tasks(), 0);
    state.enqueue_by_days(info.clone(), lifecycle::Event::default(), LC_EVENT_SRC_SCANNER);
    state.enqueue_free_version(info.clone());
    state.enqueue_tier_journal_entry(Jentry::default());
    state.enqueue_noncurrent_versions(BUCKET, vec![ObjectToDelete::default()], vec![lifecycle::Event::default()]);
    state.enqueue_noncurrent_versions(BUCKET, vec![], vec![]);
    assert_eq!((state.stats.missed_tasks(), state.stats.missed_free_vers_tasks(), state.stats.missed_tier_journal_tasks()), (2, 1, 1));

    *state.workers.write() = Some(Arc::new(Vec::new()));
    assert!(state.get_worker_ch(1).is_none(), "an empty set of workers is no worker");

    // a worker that has quit takes nothing more: the task is missed
    let quit = state_of(&server, 1);
    let worker = quit.get_worker_ch(0).unwrap();
    worker.send(None).await.unwrap();
    eventually("the worker quit", async || worker.is_closed()).await;
    quit.enqueue_by_days(info.clone(), lifecycle::Event::default(), LC_EVENT_SRC_SCANNER);
    assert_eq!(quit.stats.missed_tasks(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_state_that_is_shut_down_takes_no_task_and_counts_none_as_missed() {
    let server = server_with_bucket("lcx-shutdown").await;
    let state = state_of(&server, 1);
    state.ctx.cancel();
    let info = ObjectInfo { bucket: BUCKET.into(), name: "k".into(), ..Default::default() };
    state.enqueue_by_days(info, lifecycle::Event::default(), LC_EVENT_SRC_SCANNER);
    assert_eq!(state.stats.missed_tasks(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expired_object_is_removed_by_a_worker() {
    let server = server_with_bucket("lcx-expire").await;
    metadata_sys(&server).update(&ctx(), BUCKET, BUCKET_LIFECYCLE_CONFIG, rule_expiring_after_a_day().into_bytes()).await.unwrap();
    let state = state_of(&server, 2);
    let (info, event) = expired_object(&server, "old").await;
    state.enqueue_by_days(info, event, LC_EVENT_SRC_SCANNER);
    eventually("the object expired", async || gone(&server, "old").await).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn noncurrent_versions_free_versions_and_tier_journal_entries_are_each_handled_by_their_worker() {
    let server = server_with_bucket("lcx-ops").await;
    metadata_sys(&server).update(&ctx(), BUCKET, BUCKET_LIFECYCLE_CONFIG, rule_expiring_after_a_day().into_bytes()).await.unwrap();
    let state = state_of(&server, 1);

    // noncurrent versions: removed through the batch of the worker
    let (info, event) = expired_object(&server, "versions").await;
    let target = ObjectToDelete { object_v: ObjectV { object_name: info.name.clone(), version_id: String::new() }, ..Default::default() };
    state.enqueue_noncurrent_versions(BUCKET, vec![target], vec![event]);
    eventually("the version was removed", async || gone(&server, "versions").await).await;

    // a free version that is not one is left alone; one that is, is looked up in its tier and the failure is logged
    state.enqueue_free_version(ObjectInfo { bucket: BUCKET.into(), name: "x".into(), ..Default::default() });
    let free = ObjectInfo { bucket: BUCKET.into(), name: "x".into(), transitioned_object: TransitionedObject { free_version: true, tier: "NOSUCH".into(), name: "remote".into(), ..Default::default() }, ..Default::default() };
    state.enqueue_free_version(free);
    state.enqueue_tier_journal_entry(Jentry { bucket: BUCKET.into(), object: "x".into(), tier_name: "NOSUCH".into(), remote_object: "remote".into(), remote_version_id: String::new() });
    eventually("the queues drained", async || state.pending_tasks() == 0).await;
    assert_eq!(state.stats.missed_tasks() + state.stats.missed_free_vers_tasks() + state.stats.missed_tier_journal_tasks(), 0);
}

#[derive(Debug)]
struct Unknown;

impl ExpiryOp for Unknown {
    fn op_hash(&self) -> u64 {
        0
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_of_a_kind_nobody_handles_is_reported_and_dropped() {
    let server = server_with_bucket("lcx-unknown").await;
    let state = state_of(&server, 1);
    let worker = state.get_worker_ch(0).unwrap();
    worker.send(Some(Box::new(Unknown))).await.unwrap();
    eventually("the worker took the task", async || state.pending_tasks() == 0).await;
    // a worker that is told to quit (None) goes away
    worker.send(None).await.unwrap();
    eventually("the worker quit", async || worker.is_closed()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expiry_task_for_an_object_that_is_gone_is_dropped() {
    let server = server_with_bucket("lcx-expire-none").await;
    let state = state_of(&server, 1);
    let removed = ObjectInfo { bucket: BUCKET.into(), name: "never-existed".into(), ..Default::default() };
    state.enqueue_by_days(removed, lifecycle::Event { action: lifecycle::DELETE_ACTION, ..Default::default() }, LC_EVENT_SRC_SCANNER);
    eventually("the queue drained", async || state.pending_tasks() == 0).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_that_a_transition_rule_is_due_for_is_queued_for_transition_right_after_the_upload() {
    let server = server_with_bucket("lcx-immediate").await;
    metadata_sys(&server).update(&ctx(), BUCKET, BUCKET_LIFECYCLE_CONFIG, rule_transitioning_at_once().into_bytes()).await.unwrap();
    let transition = server.app.ilm.transition_state_now().unwrap();
    let info = server.put_object_with(BUCKET, "fresh", b"data", old_options()).await;
    assert_eq!(transition.pending_tasks(), 0);

    enqueue_transition_immediate(&server.app.ilm, info.clone(), LC_EVENT_SRC_S3_PUT_OBJECT).await;
    assert_eq!(transition.pending_tasks(), 1);
    // nothing to transition for a delete marker or a directory
    enqueue_transition_immediate(&server.app.ilm, ObjectInfo { delete_marker: true, ..info.clone() }, LC_EVENT_SRC_S3_PUT_OBJECT).await;
    enqueue_transition_immediate(&server.app.ilm, ObjectInfo { is_dir: true, ..info.clone() }, LC_EVENT_SRC_S3_PUT_OBJECT).await;
    assert_eq!(transition.pending_tasks(), 1);
    // a bucket without lifecycle and an object no rule applies to
    enqueue_transition_immediate(&server.app.ilm, ObjectInfo { bucket: "nolifecycle".into(), ..info.clone() }, LC_EVENT_SRC_S3_PUT_OBJECT).await;
    metadata_sys(&server).update(&ctx(), BUCKET, BUCKET_LIFECYCLE_CONFIG, rule_expiring_after_a_day().into_bytes()).await.unwrap();
    enqueue_transition_immediate(&server.app.ilm, info, LC_EVENT_SRC_S3_PUT_OBJECT).await;
    assert_eq!(transition.pending_tasks(), 1);
}

#[test]
fn the_name_of_a_transitioned_object_is_unique_and_shaped_by_the_deployment_and_the_bucket() {
    let first = gen_transition_obj_name("deployment", "bucket");
    let second = gen_transition_obj_name("deployment", "bucket");
    assert_ne!(first, second);
    let parts: Vec<&str> = first.split('/').collect();
    assert_eq!(parts.len(), 4, "{first}");
    assert_eq!(parts[0], gen_transition_obj_name("deployment", "bucket").split('/').next().unwrap(), "the hash follows deployment and bucket");
    assert_ne!(parts[0], gen_transition_obj_name("deployment", "other").split('/').next().unwrap());
    assert_eq!(parts[1].len(), 2);
    assert_eq!(parts[2].len(), 2);
    assert!(parts[3].starts_with(parts[1]) && parts[3][2..].starts_with(parts[2]));
}

#[test]
fn the_audit_of_a_tier_operation_is_one_flat_line() {
    let op = AuditTierOp { tier: "WARM".into(), time_to_response_ns: 12, output_bytes: 34, error: "boom".into() };
    assert_eq!(op.string(), "tier:WARM,respNS:12,tx:34,err:boom");
    assert!(is_zero_i64(&0) && !is_zero_i64(&1));
    let encoded = serde_json::to_string(&AuditTierOp { tier: "WARM".into(), ..Default::default() }).unwrap();
    assert!(encoded.contains("timeToResponseNS") && !encoded.contains("\"tx\"") && !encoded.contains("error"), "{encoded}");
}
