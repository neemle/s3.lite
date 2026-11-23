//! The metrics of batch jobs: what a status request reports, how they are loaded at start-up and purged, and the trace of one
//! object of a job.
use anyhow::anyhow;
use crate::common::{Failure, bare_state, request};
use s3lite_batch::batch_expire::BatchJobExpire;
use s3lite_batch::batch_handlers::{
    BATCH_JOB_METRIC_EXPIRE, BATCH_JOB_METRIC_KEY_ROTATION, BATCH_JOB_METRIC_REPLICATION,
    BatchJobMetric, BatchJobRequest,
};
use s3lite_batch::batch_job_info::{BatchJobInfo, BatchJobMetrics};
use s3lite_batch::batch_ports::BatchSlots;
use s3lite_config::internal::config::api;
use s3lite_crypto::internal::crypto::Type;
use s3lite_metrics::metrics;
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{BucketConfigUpdates, BucketMetadataRefresh, BucketMetadataStore, infra, save_config};
use s3lite_service_core::cmd::batch_types::{BatchError, BatchMetricsView};
use s3lite_service_core::cmd::hub_ports::{
    LifecycleSysHandle, RemoteTargetAdministration, ReplicationStatsUpdates, TierConfigEditing,
};
use s3lite_service_core::internal::event;
use s3lite_types::cmd::{HTTPRangeSpecMethods, ObjectInfo};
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
use crate::start_authorized::{expire_job, info_of};
use s3lite_ctx::Ctx;
use s3lite_services::admin_types;
use s3lite_testkit::services_server::TestServer;
use s3lite_time::Timestamp;
use std::time::Duration;

fn finished(id: &str, age: Duration) -> BatchJobInfo {
    BatchJobInfo {
        job_id: id.into(),
        job_type: "expire".into(),
        version: 1,
        complete: true,
        last_update: Timestamp::from_unix(Timestamp::now().timestamp() - age.as_secs() as i64, 0).unwrap(),
        ..Default::default()
    }
}

#[test]
fn the_report_lists_all_jobs_or_the_one_asked_for() {
    let metrics = BatchJobMetrics::default();
    metrics.save("a", &BatchJobInfo { job_id: "a".into(), objects: 1, ..Default::default() });
    metrics.save("b", &BatchJobInfo { job_id: "b".into(), objects: 2, ..Default::default() });
    let everything = metrics.report("");
    assert_eq!(everything.jobs.len(), 2);
    assert_eq!(everything.jobs["b"].job_metric.job_id, "b");
    let one = metrics.report("a");
    assert_eq!(one.jobs.keys().collect::<Vec<_>>(), vec!["a"]);
    assert!(metrics.report("unknown").jobs.is_empty());
    metrics.delete("a");
    assert!(metrics.report("a").jobs.is_empty());
    metrics.delete("never-saved");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_metrics_of_stored_jobs_are_loaded_when_the_server_starts() {
    let server = TestServer::start("metrics-init").await;
    let ctx = Ctx::background();
    let api = server.objects();
    for id in ["first", "second"] {
        let mut request = expire_job(id, "bucket", None);
        request.expire = Some(BatchJobExpire::default());
        let mut info = info_of(&request);
        info.objects = 5;
        info.update_after(&ctx, &*api, Duration::ZERO, &request).await.unwrap();
    }
    // a report that cannot be read is logged and does not stop the others
    save_config(&ctx, &api, "batch-jobs/reports/broken/batch-expire.bin", b"garbage that is no report").await.unwrap();

    let metrics = BatchJobMetrics::default();
    metrics.init(&ctx, &*api).await.unwrap();
    let report = metrics.report("");
    assert_eq!(report.jobs.len(), 2, "{:?}", report.jobs.keys().collect::<Vec<_>>());
    assert_eq!(report.jobs["first"].job_metric.expired.as_ref().unwrap().objects, 5);
}

/// Runs the purge of the job metrics (every 50 ms) for 400 ms and stops it.
async fn purge_for_a_while(server: &TestServer, ctx: &Ctx, metrics: &BatchJobMetrics) {
    let stop = ctx.child();
    let purging = {
        let stop = stop.clone();
        let infra = &server.app.infra;
        async move { metrics.purge_job_metrics(&stop, infra, Duration::from_millis(50)).await }
    };
    let watcher = {
        let stop = stop.clone();
        async move {
            tokio::time::sleep(Duration::from_millis(400)).await;
            stop.cancel();
        }
    };
    tokio::join!(purging, watcher);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn finished_jobs_that_are_old_are_forgotten_and_removed() {
    let server = TestServer::start("metrics-purge").await;
    let ctx = Ctx::background();
    let metrics = BatchJobMetrics::default();
    let old = Duration::from_secs(4 * 24 * 3600);
    metrics.save("old-complete", &finished("old-complete", old));
    metrics.save("old-failed", &BatchJobInfo { failed: true, complete: false, ..finished("old-failed", old) });
    metrics.save("old-running", &BatchJobInfo { complete: false, ..finished("old-running", old) });
    metrics.save("young-complete", &finished("young-complete", Duration::from_secs(60)));

    let mut request = BatchJobRequest { id: "old-complete".into(), expire: Some(BatchJobExpire { api_version: "v1".into(), bucket: "bucket".into(), ..Default::default() }), ..Default::default() };
    server.make_bucket("bucket").await;
    request.save(server.app, &ctx, &*server.objects()).await.unwrap();

    purge_for_a_while(&server, &ctx, &metrics).await;

    let left: Vec<String> = metrics.report("").jobs.keys().cloned().collect();
    assert!(left.contains(&"old-running".to_string()) && left.contains(&"young-complete".to_string()), "{left:?}");
    assert!(!left.contains(&"old-complete".to_string()) && !left.contains(&"old-failed".to_string()), "{left:?}");
    let mut gone = BatchJobRequest::default();
    assert!(s3lite_errkit::has(&gone.load(&ctx, &*server.objects(), "batch-jobs/old-complete").await.failure(), &BatchError::NoSuchJob));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn jobs_that_are_purged_without_an_object_layer_are_forgotten_only() {
    let bare = bare_state();
    let metrics = BatchJobMetrics::default();
    metrics.save("old", &finished("old", Duration::from_secs(5 * 24 * 3600)));
    let stop = Ctx::background().child();
    let watcher = {
        let stop = stop.clone();
        async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            stop.cancel();
        }
    };
    tokio::join!(metrics.purge_job_metrics(&stop, &bare.infra, Duration::from_millis(50)), watcher);
    assert!(metrics.report("old").jobs.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_trace_of_an_object_reaches_the_subscribers_of_its_kind_of_job() {
    let server = TestServer::start("metrics-trace").await;
    let (sender, mut receiver) = tokio::sync::mpsc::channel(10);
    let stop = tokio_util::sync::CancellationToken::new();
    server.app.tele.trace.subscribe(admin_types::TRACE_BATCH_EXPIRE, sender, stop.clone(), None).unwrap();

    let object = ObjectInfo { name: "key".into(), version_id: "v1".into(), ..Default::default() };
    let trace = server.app.batch.job_metrics().trace(server.app, BATCH_JOB_METRIC_EXPIRE, "job-1", 2);
    trace(&object, None);
    let event = receiver.recv().await.unwrap();
    assert_eq!(event.trace_type, admin_types::TRACE_BATCH_EXPIRE);
    assert!(event.func_name.contains("job-name=job-1") && event.func_name.contains("attempts=2nd"), "{}", event.func_name);
    assert_eq!(event.path, "key (versionID=v1)");
    assert!(event.error.is_empty());

    let first = server.app.batch.job_metrics().trace(server.app, BATCH_JOB_METRIC_EXPIRE, "job-1", 0);
    first(&ObjectToDelete { object_v: ObjectV { object_name: "key".into(), version_id: "v2".into() }, ..Default::default() }, Some(&anyhow!("it failed")));
    let event = receiver.recv().await.unwrap();
    assert!(!event.func_name.contains("attempts"));
    assert_eq!(event.error, "it failed");
    assert_eq!(event.path, "key (versionID=v2)");

    // a kind of job nobody subscribed to is not published
    let rotate = server.app.batch.job_metrics().trace(server.app, BATCH_JOB_METRIC_KEY_ROTATION, "job-2", 1);
    rotate(&object, None);
    assert!(receiver.try_recv().is_err());
    stop.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_subscriber_of_all_batch_jobs_gets_the_trace_of_every_kind() {
    let server = TestServer::start("metrics-trace-all").await;
    let (sender, mut receiver) = tokio::sync::mpsc::channel(10);
    let stop = tokio_util::sync::CancellationToken::new();
    server.app.tele.trace.subscribe(admin_types::TRACE_BATCH, sender, stop.clone(), None).unwrap();
    let object = ObjectInfo { name: "key".into(), ..Default::default() };
    for (metric, expected) in [(BATCH_JOB_METRIC_REPLICATION, admin_types::TRACE_BATCH_REPLICATION), (BATCH_JOB_METRIC_KEY_ROTATION, admin_types::TRACE_BATCH_KEY_ROTATION), (BATCH_JOB_METRIC_EXPIRE, admin_types::TRACE_BATCH_EXPIRE), (BatchJobMetric(9), admin_types::TRACE_BATCH_REPLICATION)] {
        server.app.batch.job_metrics().trace(server.app, metric, "job", 1)(&object, None);
        assert_eq!(receiver.recv().await.unwrap().trace_type, expected);
    }
    stop.cancel();
}

#[test]
fn the_kinds_of_job_metrics_have_readable_names() {
    assert_eq!(BATCH_JOB_METRIC_REPLICATION.string(), "Replication");
    assert_eq!(BATCH_JOB_METRIC_KEY_ROTATION.string(), "KeyRotation");
    assert_eq!(BATCH_JOB_METRIC_EXPIRE.string(), "Expire");
}
