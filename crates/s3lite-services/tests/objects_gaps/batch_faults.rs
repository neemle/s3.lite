//! Batch expire jobs over drives that refuse the deletes: what a job retries, what it counts as failed and what it leaves in place.
use crate::fixture::{BUCKET, Cluster, V1, V3};
use s3lite_ctx::Ctx;
use anyhow::anyhow;
use s3lite_batch::batch_authz::{BatchJobSubmitter, new_batch_job_submitter_with};
use s3lite_batch::batch_expire::{BatchJobExpire, BatchJobExpireFilter, BatchJobExpirePurge, ExpireObjInfo};
use s3lite_batch::batch_handlers::{BatchJobRequest, ObjTraceInfoer};
use s3lite_batch::batch_job_info::BatchJobInfo;
use s3lite_s3client::pkg::credentials;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::AuthCtx;
use s3lite_types::domain::types::batch_job_common_types::BatchJobRetry;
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
use s3lite_services::internal::auth;
use s3lite_testkit::drive_faults::Op;
use s3lite_testkit::services_server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY};
use s3lite_types::cmd::ObjectInfo;
use std::sync::Arc;

type Error = anyhow::Error;

fn submitter(cluster: &Cluster) -> BatchJobSubmitter {
    let credentials = auth::Credentials { access_key: ROOT_ACCESS_KEY.into(), secret_key: ROOT_SECRET_KEY.into(), ..Default::default() };
    new_batch_job_submitter_with(&AuthCtx::of(cluster.server.app), &credentials).expect("submitter")
}

/// A job that expires the objects of the bucket whose names the rule matches, keeping `retain_versions` versions of each.
fn job_of(cluster: &Cluster, id: &str, retain_versions: i64) -> BatchJobRequest {
    let rule = BatchJobExpireFilter { type_: "object".into(), name: "*.log".into(), purge: BatchJobExpirePurge { retain_versions, ..Default::default() }, ..Default::default() };
    // two attempts a millisecond apart: the failures of the drives are no reason to wait
    let retry = BatchJobRetry { attempts: 2, delay: 1_000_000, ..Default::default() };
    let expire = BatchJobExpire { api_version: "v1".into(), bucket: BUCKET.into(), rules: vec![rule], retry, ..Default::default() };
    BatchJobRequest { id: id.into(), user: "tester".into(), started: s3lite_time::Timestamp::now(), expire: Some(expire), submitter: Some(Arc::new(submitter(cluster))), ..Default::default() }
}

/// Runs the job as a worker of the pool would and reads the report it left.
async fn run(cluster: &Cluster, job: &BatchJobRequest) -> (std::result::Result<(), Error>, BatchJobInfo) {
    let ctx = Ctx::background();
    let outcome = job.expire.as_ref().expect("an expire job").start(&ctx, cluster.objects().clone(), job, cluster.server.app).await;
    let mut stored = BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), start_time: job.started, ..Default::default() };
    stored.load(&ctx, &**cluster.objects(), job).await.expect("the report of the job");
    (outcome, stored)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_that_the_drives_refuse_is_retried_and_counted_as_failed_and_the_next_run_removes_the_objects() {
    let cluster = Cluster::start_unversioned("bf-purge", 1).await;
    for name in ["a.log", "b.log"] {
        cluster.put_null(0, name, 10).await;
    }
    cluster.break_pool(0, Op::DeleteVersion);

    let (outcome, report) = run(&cluster, &job_of(&cluster, "bf-purge-1", 0)).await;

    outcome.expect("a job that cannot delete still ends");
    assert!(report.failed && !report.complete, "{report:?}");
    assert_eq!(report.objects_failed, 2, "every object of the rule is counted as failed once, after its attempts");
    assert_eq!(report.objects, 0);
    assert!(cluster.holds(0, "a.log", "").await && cluster.holds(0, "b.log", "").await, "nothing was removed");

    cluster.faults.clear();
    let (outcome, report) = run(&cluster, &job_of(&cluster, "bf-purge-2", 0)).await;
    outcome.expect("the job");
    assert!(report.complete, "{report:?}");
    assert!(!cluster.holds(0, "a.log", "").await && !cluster.holds(0, "b.log", "").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_older_versions_that_the_drives_refuse_to_delete_are_counted_as_failed_objects_and_delete_markers() {
    let cluster = Cluster::start("bf-versions", 1).await;
    cluster.put_version(0, "doc.log", V1, 300).await;
    cluster.marker_in(0, "doc.log", 200).await;
    cluster.put_version(0, "doc.log", V3, 100).await;
    cluster.break_pool(0, Op::DeleteVersion);

    let (outcome, report) = run(&cluster, &job_of(&cluster, "bf-versions-1", 1)).await;

    outcome.expect("the job");
    assert!(report.failed && !report.complete, "{report:?}");
    assert_eq!((report.objects_failed, report.delete_markers_failed), (1, 1), "the older version and the older marker");
    assert!(cluster.holds(0, "doc.log", V1).await, "the version stays");

    cluster.faults.clear();
    let (outcome, report) = run(&cluster, &job_of(&cluster, "bf-versions-2", 1)).await;
    outcome.expect("the job");
    assert!(report.complete, "{report:?}");
    assert!(!cluster.holds(0, "doc.log", V1).await && cluster.holds(0, "doc.log", V3).await, "only the latest version is retained");
}

#[test]
fn an_entry_of_a_batch_is_the_object_it_names_and_traces_under_its_name_and_version() {
    let mut entry = ExpireObjInfo { object_info: ObjectInfo { name: "dir/key".into(), version_id: V1.into(), ..Default::default() }, ..Default::default() };
    assert_eq!((entry.trace_obj_name(), entry.trace_version_id()), ("dir/key".to_string(), V1.to_string()));

    // the embedded object is changed through the entry
    entry.version_id = V3.to_string();
    entry.size = 42;

    assert_eq!((entry.object_info.version_id.as_str(), entry.object_info.size), (V3, 42));
    assert_eq!(entry.trace_version_id(), V3);
}
