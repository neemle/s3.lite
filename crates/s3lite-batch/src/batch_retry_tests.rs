//! How a batch job tells an outage from a denial, and what it does with each.
#![warn(unused_must_use)]
use super::*;

// --- who owns a job while it is queued, running, paused or finished ---

use crate::BatchJobPoolState;
use crate::batch_objects_tests::BatchObjects;
use s3lite_ctx::Ctx;

/// A pool with an empty queue and no jobs: enough to drive the ownership machine.
fn pool() -> BatchJobPool {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let (job_tx, job_rx) = tokio::sync::mpsc::channel(4);
    let (kill_tx, kill_rx) = tokio::sync::mpsc::channel(1);
    BatchJobPool {
        ctx: Ctx::background(),
        obj_layer: Arc::new(BatchObjects::default()),
        mu: parking_lot::Mutex::new(()),
        job_ch: job_tx,
        job_ch_rx: Arc::new(tokio::sync::Mutex::new(job_rx)),
        jmu: parking_lot::Mutex::new(BatchJobPoolState::default()),
        worker_kill_ch: kill_tx,
        worker_kill_rx: Arc::new(tokio::sync::Mutex::new(kill_rx)),
        worker_size: std::sync::atomic::AtomicI64::new(0),
        app,
        host: app.host_ports(),
    }
}

fn request(id: &str) -> Arc<BatchJobRequest> {
    Arc::new(BatchJobRequest { id: id.to_string(), ..Default::default() })
}

/// The pool holds one record for `job`, in the given state.
fn admit(pool: &BatchJobPool, job: &Arc<BatchJobRequest>, state: &str) {
    pool.jmu.lock().job_owners.insert(job.id.clone(), BatchJobOwner { req: Some(job.clone()), state: state.to_string(), ..Default::default() });
}

// --- whether the credential of a StartBatchJob request may start a job at all ---

use crate::tests::{TestBatchPolicies, TestIam, state_with_batch_authz};
use ::http::{HeaderMap, Method, Uri};
use s3lite_types::reloc::iam::UserIdentity;

const ROOT_KEY: &str = "root-account";
const ROOT_SECRET: &str = "root-secret";

// The refusal of a request that was not accepted. The accepted answer carries the
// object layer, which has no Debug, so expect_err cannot be used on it.
fn refused<T>(answer: std::result::Result<T, APIError>, why: &str) -> APIError {
    match answer {
        Ok(_) => panic!("{}: the request was accepted instead", why),
        Err(answer) => answer,
    }
}

// The head of the admin request that asked for the job, as the handler saw it.
fn start_head() -> ReqHead {
    ReqHead::new(&Method::POST, &"/s3lite/admin/v3/batch/start".parse::<Uri>().unwrap(), &HeaderMap::new(), "127.0.0.1:1", false)
}

fn account(access_key: &str, secret: &str) -> auth::Credentials {
    auth::Credentials { access_key: access_key.to_string(), secret_key: secret.to_string(), ..Default::default() }
}

fn policy_of(document: &str) -> policy::Policy {
    policy::Policy::unmarshal_json(document.as_bytes()).expect("a valid policy document")
}

// The identity store behind a submitter that the cache still knows: `store_unreachable`
// is the live store failing, `decisions_ready` whether IAM may decide at all right now.
fn store_holding(access_key: &str, identity: UserIdentity, store_unreachable: bool, decisions_ready: bool) -> TestIam {
    TestIam { identities: parking_lot::RwLock::new(std::collections::HashMap::from([(access_key.to_string(), identity)])), store_unreachable, decisions_ready }
}

// A process state whose IAM has loaded, holds `access_key`, and maps `mapped` onto it.
fn state_holding(access_key: &str, identity: UserIdentity, mapped: Option<policy::Policy>) -> &'static AppState {
    let app = state_with_batch_authz(TestIam::holding(access_key, identity), TestBatchPolicies { mapped, ..Default::default() });
    let mut root = app.iam.active_cred.write();
    root.access_key = ROOT_KEY.to_string();
    root.secret_key = ROOT_SECRET.to_string();
    app
}

// --- the admin request that asks for a batch job to start ---

use crate::tests::TestNotify;
use ::http::HeaderValue;
use sha2::Digest as _;
use s3lite_ports::cmd::object_api_interface::BucketOptions;

const BATCH_START_PATH: &str = "/s3lite/admin/v3/batch/start";

// The head of a StartBatchJob request signed by `access_key` for the admin surface, as the HTTP layer hands it to the handler.
fn signed_start_head(access_key: &str, secret: &str) -> ReqHead {
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let day = stamp[..8].to_string();
    let amz_date = s3s_sigv4::AmzDate::parse(&stamp).expect("a timestamp of the right shape");
    let hash = hex::encode(sha2::Sha256::digest(b""));
    let canonical = format!("POST\n{BATCH_START_PATH}\n\nhost:example.test\nx-amz-date:{stamp}\n\nhost;x-amz-date\n{hash}");
    let string_to_sign = s3s_sigv4::create_string_to_sign(&canonical, &amz_date, "us-east-1", "s3");
    let signature = s3s_sigv4::calculate_signature(&string_to_sign, secret, &amz_date, "us-east-1", "s3");
    let authorization = format!("AWS4-HMAC-SHA256 Credential={access_key}/{day}/us-east-1/s3/aws4_request, SignedHeaders=host;x-amz-date, Signature={signature}");

    let mut headers = HeaderMap::new();
    for (name, value) in [("host", "example.test".to_string()), ("x-amz-date", stamp), ("x-amz-content-sha256", hash), ("authorization", authorization)] {
        headers.insert(::http::header::HeaderName::from_bytes(name.as_bytes()).expect("a legal header name"), HeaderValue::from_str(&value).expect("a legal header value"));
    }
    ReqHead::new(&Method::POST, &BATCH_START_PATH.parse::<Uri>().unwrap(), &headers, "127.0.0.1:1", false)
}

// A process state ready to accept a batch job: an object layer over `store`, a notification hub, and a loaded IAM.
fn state_ready_to_start(store: Arc<BatchObjects>, iam: TestIam, policies: TestBatchPolicies) -> &'static AppState {
    let app = state_with_batch_authz(iam, policies);
    {
        let mut root = app.iam.active_cred.write();
        root.access_key = ROOT_KEY.to_string();
        root.secret_key = ROOT_SECRET.to_string();
    }
    app.infra.objects.svc_set(Some(store));
    app.notify.notification_sys.svc_set(Some(Arc::new(TestNotify)));
    app
}

fn store_with(versions: bool, buckets: &[&str]) -> Arc<BatchObjects> {
    let store = Arc::new(BatchObjects { local_versioning: std::sync::Mutex::new(versions), ..Default::default() });
    for bucket in buckets {
        store.buckets.lock().unwrap().insert(bucket.to_string());
    }
    store
}

#[path = "batch_retry_tests/job_outage_tests.rs"]
mod job_outage_tests;
#[path = "batch_retry_tests/job_start_tests.rs"]
mod job_start_tests;
