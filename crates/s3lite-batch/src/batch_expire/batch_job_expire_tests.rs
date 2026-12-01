// --- what one expire definition is worth: what it may ask for, what it reports, and when it is refused ---

use super::*;
use crate::batch_expire::constants::BATCH_JOB_EXPIRE_OBJECT;
use crate::batch_objects_tests::BatchObjects;
use crate::internal::auth;
use crate::internal::bucket::versioning;
use s3lite_service_core::cmd::BucketVersioningQueries;
use crate::pkg::policy;
use crate::tests::{TestBatchPolicies, TestIam, state_with_policies};
use crate::{AuthCtx, UserIdentity, new_batch_job_submitter_with};
use s3lite_kernel::domain::kernel::roundtrip::{HttpRequest, HttpResponse, ReqBody, RoundTripper};
use std::sync::Mutex;

fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

/// The transport a notification is posted over: it answers what the test asks and records the request it was given.
struct Endpoint {
    status: http::StatusCode,
    // A transport that never answers: the notification has to be cut off.
    silent: bool,
    // A transport that answers with an error instead of a response.
    fail: bool,
    // Stopped while the endpoint is still answering: what a cancelled job looks like from inside a request.
    stop: Option<Ctx>,
    asked: Mutex<Vec<(String, String, String)>>,
}

#[async_trait::async_trait]
impl RoundTripper for Endpoint {
    async fn round_trip_streaming(&self, _: http::Request<ReqBody>) -> Result<http::Response<ReqBody>> {
        panic!("a batch notification is posted as a buffered request")
    }

    async fn round_trip(&self, request: HttpRequest) -> Result<HttpResponse> {
        self.asked.lock().unwrap().push((request.method().to_string(), request.uri().to_string(), request.headers().get("Authorization").map(|value| value.to_str().unwrap_or_default().to_string()).unwrap_or_default()));
        if self.silent {
            if let Some(ctx) = &self.stop {
                ctx.cancel_with_cause(Some(anyhow!("a drive went down")));
            }
            std::future::pending::<()>().await;
        }
        if self.fail {
            return Err(anyhow!("the endpoint refused the connection"));
        }
        Ok(http::Response::builder().status(self.status).body(Bytes::new()).expect("a response"))
    }
}

/// A job definition whose only difference from the next one is where it reports to.
fn notifier(endpoint: &str, token: &str) -> BatchJobExpire {
    BatchJobExpire { notification_cfg: BatchJobNotification { endpoint: endpoint.to_string(), token: token.to_string(), ..Default::default() }, ..Default::default() }
}

/// A transport installed as the one for external instances.
fn transport(app: &AppState, status: http::StatusCode, silent: bool) -> Arc<Endpoint> {
    let endpoint = Arc::new(Endpoint { status, silent, fail: false, stop: None, asked: Mutex::new(Vec::new()) });
    app.repl.set_instance_transport(endpoint.clone());
    endpoint
}

#[tokio::test]
async fn a_job_without_a_notification_endpoint_reports_nothing() {
    let app = app();
    let ctx = Ctx::background();

    notifier("", "").notify(&app.repl, &ctx, b"{}".to_vec()).await.expect("a job with no endpoint has nothing to report");
}

#[tokio::test]
async fn a_notification_with_no_transport_for_external_instances_is_not_sent() {
    let app = app();
    let ctx = Ctx::background();

    let error = notifier("https://hooks.example.com/batch", "").notify(&app.repl, &ctx, b"{}".to_vec()).await.expect_err("there is nothing to post the report to");

    assert_eq!(error.to_string(), "remote instance transport is not initialized", "the job says why it could not report");
}

#[tokio::test]
async fn a_job_that_reports_to_its_endpoint_posts_its_body_with_the_token() {
    let app = app();
    let endpoint = transport(app, http::StatusCode::OK, false);
    let ctx = Ctx::background();

    notifier("https://hooks.example.com/batch", "Bearer signed").notify(&app.repl, &ctx, b"{\"job\":\"job-1\"}".to_vec()).await.expect("the endpoint answered 200");

    assert_eq!(*endpoint.asked.lock().unwrap(), vec![("POST".to_string(), "https://hooks.example.com/batch".to_string(), "Bearer signed".to_string())], "the report is posted to the endpoint with the token the job was configured with");
}

#[tokio::test]
async fn an_endpoint_that_answers_with_an_error_fails_the_notification() {
    let app = app();
    let endpoint = transport(app, http::StatusCode::BAD_GATEWAY, false);
    let ctx = Ctx::background();

    let error = notifier("https://hooks.example.com/batch", "").notify(&app.repl, &ctx, b"{}".to_vec()).await.expect_err("an endpoint that refuses the report is an error");

    assert_eq!(error.to_string(), "502 Bad Gateway", "what the endpoint answered is what the job reports");
    assert_eq!(endpoint.asked.lock().unwrap()[0].2, "", "a notification without a token sends no Authorization header");
}

#[tokio::test(start_paused = true)]
async fn an_endpoint_that_never_answers_is_cut_off_after_its_ten_seconds() {
    let app = app();
    let endpoint = transport(app, http::StatusCode::OK, true);
    let ctx = Ctx::background();

    let error = notifier("https://hooks.example.com/batch", "").notify(&app.repl, &ctx, b"{}".to_vec()).await.expect_err("an endpoint that never answers does not hold the job");

    assert_eq!(error.to_string(), "context deadline exceeded", "the notification gives up after ten seconds");
    assert_eq!(endpoint.asked.lock().unwrap().len(), 1, "the request was sent once");
}

/// A transport that is still answering when the job it serves stops.
fn stopping_transport(app: &AppState, ctx: &Ctx) -> Arc<Endpoint> {
    let endpoint = Arc::new(Endpoint { status: http::StatusCode::OK, silent: true, fail: false, stop: Some(ctx.clone()), asked: Mutex::new(Vec::new()) });
    app.repl.set_instance_transport(endpoint.clone());
    endpoint
}

#[tokio::test]
async fn a_notification_of_a_job_that_stopped_is_not_sent() {
    let app = app();
    let ctx = Ctx::background();
    let endpoint = stopping_transport(app, &ctx);

    let error = notifier("https://hooks.example.com/batch", "").notify(&app.repl, &ctx, b"{}".to_vec()).await.expect_err("a stopped job stops waiting for its endpoint");

    assert_eq!(error.to_string(), "context canceled");
    assert_eq!(endpoint.asked.lock().unwrap().len(), 1, "the request went out and was abandoned with the job");
}

#[test]
fn a_job_that_filters_nothing_asks_for_the_four_actions_on_one_version() {
    let expire = BatchJobExpire { bucket: "photos".to_string(), ..Default::default() };

    let requests = expire.expire_authz_requests("a.jpg", "v-1", "env=prod");

    assert_eq!(requests.iter().map(|request| (request.action.0, request.version_id.as_str())).collect::<Vec<_>>(),
        vec![("s3:GetObject", "v-1"), ("s3:GetObjectVersion", "v-1"), ("s3:DeleteObject", "v-1"), ("s3:DeleteObjectVersion", "v-1")],
        "the run reads the version and deletes it, each as an object and as a version");
    assert!(requests.iter().all(|request| request.bucket == "photos" && request.object == "a.jpg" && request.tags == "env=prod"), "every action is taken over the same version, with the tags it has");
    assert!(!expire.tags_filtered(), "a job without a tag rule does not read the tags of a version");
}

#[test]
fn a_job_that_filters_by_tags_may_also_read_them() {
    let expire = BatchJobExpire { bucket: "photos".to_string(), rules: vec![BatchJobExpireFilter { type_: BATCH_JOB_EXPIRE_OBJECT.to_string(), tags: vec![crate::BatchJobKV { key: "env".to_string(), value: "prod".to_string(), ..Default::default() }], ..Default::default() }], ..Default::default() };

    let requests = expire.expire_authz_requests("a.jpg", "v-1", "");

    assert_eq!(requests.iter().map(|request| request.action.0).collect::<Vec<_>>(),
        vec!["s3:GetObject", "s3:GetObjectVersion", "s3:DeleteObject", "s3:DeleteObjectVersion", "s3:GetObjectTagging", "s3:GetObjectVersionTagging"],
        "a rule that filters by tags adds the two reads of the tags");
    assert!(expire.tags_filtered());
}

#[test]
fn a_version_of_a_non_versioned_bucket_is_authorized_as_the_null_version() {
    let expire = BatchJobExpire { bucket: "photos".to_string(), ..Default::default() };

    let requests = expire.expire_authz_requests("a.jpg", "", "");

    assert!(requests.iter().all(|request| request.version_id == NULL_VERSION_ID), "an empty version ID would address the key, not the version the walk matched");
}

fn definition() -> BatchJobExpire {
    BatchJobExpire { api_version: BATCH_EXPIRE_API_VERSION.to_string(), bucket: "photos".to_string(), rules: vec![BatchJobExpireFilter { type_: BATCH_JOB_EXPIRE_OBJECT.to_string(), ..Default::default() }], ..Default::default() }
}

fn store_with_bucket() -> Arc<BatchObjects> {
    let store = Arc::new(BatchObjects::default());
    store.buckets.lock().unwrap().insert("photos".to_string());
    store
}

#[tokio::test]
async fn a_job_of_another_api_version_is_refused_before_the_bucket_is_asked_about() {
    let ctx = Ctx::background();
    let store = store_with_bucket();
    let job = BatchJobRequest { id: "job-1".to_string(), expire: Some(definition()), ..Default::default() };

    let error = BatchJobExpire { api_version: "v2".to_string(), ..definition() }.ensure_valid(&ctx, &job, &*store).await.expect_err("only the supported api version is accepted");

    assert!(error.to_string().contains("Unsupported batch expire API version"), "{error}");
    assert!(store.walks.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_job_without_a_bucket_is_refused() {
    let ctx = Ctx::background();
    let store = store_with_bucket();
    let job = BatchJobRequest { id: "job-1".to_string(), expire: Some(definition()), ..Default::default() };

    let error = BatchJobExpire { api_version: BATCH_EXPIRE_API_VERSION.to_string(), ..Default::default() }.ensure_valid(&ctx, &job, &*store).await.expect_err("a job must name the bucket it expires");

    assert!(error.to_string().contains("Bucket argument missing"), "{error}");
}

#[tokio::test]
async fn a_job_whose_rule_the_server_cannot_understand_is_refused() {
    let ctx = Ctx::background();
    let store = store_with_bucket();
    let job = BatchJobRequest { id: "job-1".to_string(), expire: Some(definition()), ..Default::default() };
    let mut expire = definition();
    expire.rules = vec![BatchJobExpireFilter { type_: "everything".to_string(), ..Default::default() }];

    let error = expire.ensure_valid(&ctx, &job, &*store).await.expect_err("a rule the server does not know cannot be run");

    assert!(error.to_string().contains("Invalid batch expire rule"), "{error}");
}

#[tokio::test]
async fn a_job_that_does_not_record_who_submitted_it_is_refused_before_it_walks_anything() {
    let app = app();
    let store = store_with_bucket();
    let job = BatchJobRequest { id: "job-1".to_string(), expire: Some(definition()), ..Default::default() };
    let ctx = Ctx::background();

    definition().start(&ctx, store.clone(), &job, app).await.expect("a job that cannot be authorized ends without an error");

    let path = BatchJobInfo { job_id: "job-1".to_string(), job_type: "expire".to_string(), ..Default::default() }.get_job_report_path().expect("an expire job writes an expire report");
    assert!(store.documents.lock().unwrap().contains_key(&path), "the refusal of the job was saved in the meta volume");
    assert!(store.walks.lock().unwrap().is_empty() && store.version_deletes.lock().unwrap().is_empty(), "a refused job never walks the bucket");
}

#[tokio::test]
async fn a_job_that_is_authorized_walks_its_bucket_and_ends() {
    let app = state_with_policies(TestIam::holding("worker-key", UserIdentity { credentials: account(), ..Default::default() }), Arc::new(TestBatchPolicies { mapped: Some(listings_allow()), ..Default::default() }));
    app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Versioning(versioning::Versioning::default()))));
    let store = store_with_bucket();
    let mut job = BatchJobRequest { id: "job-1".to_string(), expire: Some(definition()), ..Default::default() };
    job.submitter = Some(Arc::new(new_batch_job_submitter_with(&AuthCtx::of(app), &account()).expect("a submitted job records the credential that submitted it")));
    let ctx = Ctx::background();

    definition().start(&ctx, store.clone(), &job, app).await.expect("an authorized job runs to its end");

    assert_eq!(*store.walks.lock().unwrap(), vec![("photos".to_string(), String::new())], "the job walked the whole bucket once");
    let path = BatchJobInfo { job_id: "job-1".to_string(), job_type: "expire".to_string(), ..Default::default() }.get_job_report_path().expect("an expire job writes an expire report");
    assert!(store.documents.lock().unwrap().contains_key(&path), "the state of the finished job was saved in the meta volume");
}

/// The versioning system of the buckets: the run only asks it what a bucket is.
struct Versioning(versioning::Versioning);
s3lite_service_core::impl_hub_any!(Versioning);

#[async_trait::async_trait]
impl BucketVersioningQueries for Versioning {
    async fn enabled(&self, _: &str) -> bool { self.0.enabled() }
    async fn prefix_enabled(&self, _: &str, prefix: &str) -> bool { self.0.prefix_enabled(prefix) }
    async fn suspended(&self, _: &str) -> bool { self.0.suspended() }
    async fn prefix_suspended(&self, _: &str, prefix: &str) -> bool { self.0.prefix_suspended(prefix) }
    async fn get_value(&self, _: &str) -> anyhow::Result<versioning::Versioning> { Ok(self.0.clone()) }
}

/// The two listings an expire job must be allowed before it walks its bucket.
fn listings_allow() -> policy::Policy {
    policy::Policy::unmarshal_json(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:ListBucket","s3:ListBucketVersions"],"Resource":["arn:aws:s3:::photos"]}]}"#.as_bytes()).expect("a valid policy document")
}

fn account() -> auth::Credentials {
    auth::Credentials { access_key: "worker-key".to_string(), secret_key: "secret".to_string(), parent_user: "worker-key".to_string(), ..Default::default() }
}

/// A transport that answers the request with an error instead of a response.
fn broken_transport(app: &AppState) -> Arc<Endpoint> {
    let endpoint = Arc::new(Endpoint { status: http::StatusCode::OK, silent: false, fail: true, stop: None, asked: Mutex::new(Vec::new()) });
    app.repl.set_instance_transport(endpoint.clone());
    endpoint
}

#[tokio::test]
async fn an_endpoint_whose_transport_answers_with_an_error_fails_the_notification() {
    let app = app();
    let endpoint = broken_transport(app);
    let ctx = Ctx::background();

    let error = notifier("https://hooks.example.com/batch", "").notify(&app.repl, &ctx, b"{}".to_vec()).await.expect_err("a transport that carries no response is an error");

    assert_eq!(error.to_string(), "the endpoint refused the connection", "what the transport answered is what the job reports");
    assert_eq!(endpoint.asked.lock().unwrap().len(), 1, "the request went out and failed on the way");
}

#[tokio::test]
async fn an_endpoint_that_is_not_a_usable_address_is_reported_and_never_sent() {
    let app = app();
    let endpoint = transport(app, http::StatusCode::OK, false);
    let ctx = Ctx::background();

    let error = notifier("https://hooks.example.com/not a uri", "").notify(&app.repl, &ctx, b"{}".to_vec()).await.expect_err("the endpoint of the job is not a request the transport can carry");

    assert!(endpoint.asked.lock().unwrap().is_empty(), "a malformed endpoint never reaches the transport");
    assert_ne!(error.to_string(), "remote instance transport is not initialized", "the job does not blame the transport for an endpoint it cannot parse itself");
}

// The worker count of a run is read from the server environment once per process, so a server configured without one is exercised in a child.
const START_CHILD: &str = "S3LITE_BATCH_EXPIRE_START_UNIT_CHILD";
const START_TEST: &str = "batch_expire::batch_job_expire::batch_job_expire_tests::a_job_of_a_server_configured_without_expire_workers_does_not_start";

#[tokio::test]
async fn a_job_of_a_server_configured_without_expire_workers_does_not_start() {
    if std::env::var_os(START_CHILD).is_some() {
        let app = state_with_policies(TestIam::holding("worker-key", UserIdentity { credentials: account(), ..Default::default() }), Arc::new(TestBatchPolicies { mapped: Some(listings_allow()), ..Default::default() }));
        app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Versioning(versioning::Versioning::default()))));
        let store = store_with_bucket();
        let mut job = BatchJobRequest { id: "job-1".to_string(), expire: Some(definition()), ..Default::default() };
        job.submitter = Some(Arc::new(new_batch_job_submitter_with(&AuthCtx::of(app), &account()).expect("a submitted job records the credential that submitted it")));
        let ctx = Ctx::background();

        let error = definition().start(&ctx, store.clone(), &job, app).await.expect_err("the server cannot build the workers of the run");
        assert_eq!(error.to_string(), "n must be > 0", "the server says the worker count it was configured with is not usable");
        assert!(store.walks.lock().unwrap().is_empty(), "a run that could not start walked nothing");
        return;
    }

    let output = std::process::Command::new(std::env::current_exe().expect("the test binary itself"))
        .args(["--exact", START_TEST, "--nocapture"])
        .env(START_CHILD, "1")
        .env("_S3LITE_BATCH_EXPIRATION_WORKERS", "0")
        .output()
        .expect("the child could not be run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(output.status.success() && stdout.contains("1 passed"), "the child should have seen the refused worker count: {stdout}\n{stderr}");
}

#[tokio::test]
async fn a_job_whose_retry_plan_counts_negative_attempts_is_refused() {
    let ctx = Ctx::background();
    let store = store_with_bucket();
    let job = BatchJobRequest { id: "job-1".to_string(), expire: Some(definition()), ..Default::default() };
    let mut expire = definition();
    expire.retry = BatchJobRetry { attempts: -1, ..Default::default() };

    let error = expire.ensure_valid(&ctx, &job, &*store).await.expect_err("a retry plan with negative attempts cannot be run");

    assert!(error.to_string().contains("Invalid batch expire retry configuration"), "the retry plan is reported as the broken part of the job: {error}");
    assert!(store.walks.lock().unwrap().is_empty(), "a job with a broken retry plan never walks its bucket");
}
