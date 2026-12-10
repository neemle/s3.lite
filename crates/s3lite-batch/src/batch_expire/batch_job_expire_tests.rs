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

/// A transport that is still answering when the job it serves stops.
fn stopping_transport(app: &AppState, ctx: &Ctx) -> Arc<Endpoint> {
    let endpoint = Arc::new(Endpoint { status: http::StatusCode::OK, silent: true, fail: false, stop: Some(ctx.clone()), asked: Mutex::new(Vec::new()) });
    app.repl.set_instance_transport(endpoint.clone());
    endpoint
}

fn definition() -> BatchJobExpire {
    BatchJobExpire { api_version: BATCH_EXPIRE_API_VERSION.to_string(), bucket: "photos".to_string(), rules: vec![BatchJobExpireFilter { type_: BATCH_JOB_EXPIRE_OBJECT.to_string(), ..Default::default() }], ..Default::default() }
}

fn store_with_bucket() -> Arc<BatchObjects> {
    let store = Arc::new(BatchObjects::default());
    store.buckets.lock().unwrap().insert("photos".to_string());
    store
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

#[path = "batch_job_expire_tests/job_endpoint_tests.rs"]
mod job_endpoint_tests;
