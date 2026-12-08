//! Batch jobs under settings that come from the environment of the process (which no other test may see: the tests of this
//! binary take turns) and jobs that run one object at a time, so that something can happen to the cluster while they run.
#![allow(dead_code)]
#[path = "../ab_batch_jobs/prelude.rs"]
mod prelude;
#[path = "../ab_batch_jobs/common.rs"]
mod common;

use crate::common::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_services::internal::kms;
use s3lite_testkit::services_server::TestServer;
use std::sync::Arc;
use std::time::Duration;

/// The tests change the environment of the process, so one runs at a time.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const EXPIRE_WORKERS: &str = "_S3LITE_BATCH_EXPIRATION_WORKERS";
const ROTATE_WORKERS: &str = "_S3LITE_BATCH_KEYROTATION_WORKERS";
const REPLICATE_WORKERS: &str = "_S3LITE_BATCH_REPLICATION_WORKERS";
const PERSIST_TIMEOUT: &str = "_S3LITE_BATCH_PERSIST_TIMEOUT_SECS";

fn set(name: &str, value: &str) {
    s3lite_kernel::pkg::envname::override_var(name, Some(value));
}

fn expire_definition() -> BatchJobExpire {
    BatchJobExpire { api_version: "v1".into(), bucket: "bucket".into(), rules: vec![BatchJobExpireFilter { type_: "object".into(), name: "*.log".into(), ..Default::default() }], ..Default::default() }
}

fn rotate_definition() -> BatchJobKeyRotateV1 {
    BatchJobKeyRotateV1 { api_version: "v1".into(), bucket: "bucket".into(), encryption: BatchJobKeyRotateEncryption { type_: SSES3, ..Default::default() }, ..Default::default() }
}

/// A pull from an endpoint nobody listens at: a run that gets as far as asking it would fail there.
fn replicate_request(id: &str, submitter: BatchJobSubmitter) -> BatchJobRequest {
    let credentials = BatchJobReplicateCredentials { access_key: "remoteaccess".into(), secret_key: "remotesecret123".into(), session_token: String::new() };
    let source = BatchJobReplicateSource { type_: batch_job_replicate_resource_remote(), bucket: "remote".into(), endpoint: "http://127.0.0.1:9".into(), path: "on".into(), creds: credentials, ..Default::default() };
    let target = BatchJobReplicateTarget { type_: batch_job_replicate_resource_remote(), bucket: "bucket".into(), ..Default::default() };
    let replicate = BatchJobReplicateV1 { api_version: "v1".into(), source, target, ..Default::default() };
    BatchJobRequest { id: id.into(), user: "tester".into(), started: s3lite_time::Timestamp::now(), replicate: Some(replicate), submitter: Some(Arc::new(submitter)), ..Default::default() }
}

fn expire_request(id: &str, submitter: BatchJobSubmitter) -> BatchJobRequest {
    BatchJobRequest { id: id.into(), user: "tester".into(), started: s3lite_time::Timestamp::now(), expire: Some(expire_definition()), submitter: Some(Arc::new(submitter)), ..Default::default() }
}

fn rotate_request(id: &str, submitter: BatchJobSubmitter) -> BatchJobRequest {
    BatchJobRequest { id: id.into(), user: "tester".into(), started: s3lite_time::Timestamp::now(), key_rotate: Some(rotate_definition()), submitter: Some(Arc::new(submitter)), ..Default::default() }
}

async fn report_of(server: &TestServer, job: &BatchJobRequest) -> BatchJobInfo {
    let mut report = BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), start_time: job.started, ..Default::default() };
    report.load(&Ctx::background(), &*server.objects(), job).await.expect("the report of the job");
    report
}

async fn put_encrypted(server: &TestServer, object: &str) {
    let mut head = request_head("PUT", "/bucket/key");
    head.headers.insert(::http::HeaderName::from_static("x-amz-server-side-encryption"), "AES256".parse().unwrap());
    let mut metadata = std::collections::HashMap::new();
    set_encryption_metadata(server.app.host_ports(), &head, "bucket", object, &mut metadata).await.expect("sealed metadata");
    server.put_object_with("bucket", object, b"data of the object", ObjectOptions { user_defined: metadata, ..Default::default() }).await;
}

fn install_kms(server: &TestServer) {
    server.app.cells.cfg.kms.svc_set(Some(Arc::new(*kms::new_builtin("key-1", &[7u8; 32]).expect("builtin kms"))));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_count_that_is_no_number_or_no_count_refuses_the_job() {
    let _turn = TURN.lock().await;
    let server = TestServer::start("batch-env-workers").await;
    server.make_bucket("bucket").await;
    let ctx = Ctx::background();
    for value in ["many", "0"] {
        set(EXPIRE_WORKERS, value);
        set(ROTATE_WORKERS, value);
        let job = expire_request(&format!("job-expire-{value}"), submitter_of(&server, &root_credentials()));
        let refused = job.expire.as_ref().unwrap().start(&ctx, server.objects(), &job, server.app).await;
        let job = rotate_request(&format!("job-rotate-{value}"), submitter_of(&server, &root_credentials()));
        let rotation_refused = job.key_rotate.as_ref().unwrap().start(&ctx, server.objects(), job.clone(), server.app).await;
        s3lite_kernel::pkg::envname::drop_override(EXPIRE_WORKERS);
        s3lite_kernel::pkg::envname::drop_override(ROTATE_WORKERS);
        assert!(refused.is_err(), "{value}");
        assert!(rotation_refused.is_err(), "{value}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_count_that_is_no_number_or_no_count_stops_a_replication_before_its_first_copy() {
    let _turn = TURN.lock().await;
    let server = TestServer::start("batch-env-replicate-workers").await;
    server.make_bucket("bucket").await;
    for value in ["many", "0"] {
        set(REPLICATE_WORKERS, value);
        let job = Arc::new(replicate_request(&format!("job-replicate-{value}"), submitter_of(&server, &root_credentials())));
        let replicate = job.replicate.as_ref().unwrap();
        let refused = replicate.start(&Ctx::background(), server.objects(), job.clone(), server.app).await;
        s3lite_kernel::pkg::envname::drop_override(REPLICATE_WORKERS);
        assert!(refused.is_err(), "{value}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expire_job_whose_report_cannot_be_saved_in_time_goes_on_without_saving_it() {
    let _turn = TURN.lock().await;
    set(PERSIST_TIMEOUT, "0");
    let server = TestServer::start("expire-env-persist").await;
    server.make_bucket("bucket").await;
    for index in 0..3 {
        server.put_object("bucket", &format!("logs/{index}.log"), b"log").await;
    }
    let job = expire_request("job-expire-persist", submitter_of(&server, &root_credentials()));
    let outcome = job.expire.as_ref().unwrap().start(&Ctx::background(), server.objects(), &job, server.app).await;
    s3lite_kernel::pkg::envname::drop_override(PERSIST_TIMEOUT);
    outcome.unwrap();
}

/// What happens to the cluster while the job runs.
#[derive(Clone, Copy, PartialEq)]
enum Event {
    SubmitterDeleted,
    IamGoesAway,
}

async fn happen(server: &TestServer, event: Event) {
    match event {
        Event::SubmitterDeleted => delete_user(server, "worker").await,
        Event::IamGoesAway => {
            let sys = server.app.iam.iam_sys.as_ref();
            server.app.iam.iam_sys.svc_set(None);
            tokio::time::sleep(Duration::from_millis(1500)).await;
            server.app.iam.iam_sys.svc_set(sys);
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expire_job_that_loses_its_submitter_or_the_iam_while_it_runs_ends_or_pauses() {
    let _turn = TURN.lock().await;
    set(EXPIRE_WORKERS, "1");
    for (tag, event) in [("expire-env-deleted", Event::SubmitterDeleted), ("expire-env-iam", Event::IamGoesAway)] {
        let server = TestServer::start(tag).await;
        server.make_bucket("bucket").await;
        for index in 0..70 {
            server.put_object("bucket", &format!("logs/{index:02}.log"), b"log").await;
        }
        let worker = job_user(&server, "worker").await;
        server.app.batch.batch_config.write().expiration_workers_wait = Duration::from_millis(600);
        let job = expire_request(&format!("job-{tag}"), submitter_of(&server, &worker));
        let running = {
            let (objects, job, app) = (server.objects(), job.clone(), server.app);
            tokio::spawn(async move { job.expire.as_ref().unwrap().start(&Ctx::background(), objects, &job, app).await })
        };

        tokio::time::sleep(Duration::from_millis(900)).await;
        happen(&server, event).await;
        let outcome = tokio::time::timeout(Duration::from_secs(60), running).await.expect("the job ends").unwrap();
        server.app.batch.batch_config.write().expiration_workers_wait = Duration::ZERO;

        let report = report_of(&server, &job).await;
        assert!(!report.complete, "{tag}: {outcome:?} {report:?}");
    }
    s3lite_kernel::pkg::envname::drop_override(EXPIRE_WORKERS);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rotation_that_loses_its_submitter_or_the_iam_while_it_runs_ends_or_pauses() {
    let _turn = TURN.lock().await;
    set(ROTATE_WORKERS, "1");
    for (tag, event) in [("rotate-env-deleted", Event::SubmitterDeleted), ("rotate-env-iam", Event::IamGoesAway)] {
        let server = TestServer::start(tag).await;
        install_kms(&server);
        server.make_bucket("bucket").await;
        for index in 0..8 {
            put_encrypted(&server, &format!("secret-{index}")).await;
        }
        let worker = job_user(&server, "worker").await;
        server.app.batch.batch_config.write().key_rotation_workers_wait = Duration::from_millis(500);
        let job = rotate_request(&format!("job-{tag}"), submitter_of(&server, &worker));
        let running = {
            let (objects, job, app) = (server.objects(), job.clone(), server.app);
            tokio::spawn(async move { job.key_rotate.as_ref().unwrap().start(&Ctx::background(), objects, job.clone(), app).await })
        };

        tokio::time::sleep(Duration::from_millis(900)).await;
        happen(&server, event).await;
        let outcome = tokio::time::timeout(Duration::from_secs(60), running).await.expect("the job ends").unwrap();
        server.app.batch.batch_config.write().key_rotation_workers_wait = Duration::ZERO;

        let report = report_of(&server, &job).await;
        assert!(!report.complete, "{tag}: {outcome:?} {report:?}");
    }
    s3lite_kernel::pkg::envname::drop_override(ROTATE_WORKERS);
}
