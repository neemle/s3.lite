//! The edges of the batch job calls: the job id and its section, the listing of what is on disk, a job on another node, a
//! submitter that may not act on the buckets of its job, and the defaults of a definition.
use super::admin_support::proxy_to;
use super::server::TestServer;
use anyhow::anyhow;
use crate::cmd::node;
use crate::cmd::batch_admin_handlers::{
    batch_authorization_error, batch_request_of_id, collect_batch_jobs, parse_batch_job,
};
use crate::cmd::peer_rest_server::reply;
use s3lite_config::internal::config::drive;
use s3lite_erasure::env::EngineHost;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_metacache::host::MetacacheHost;
use s3lite_policy::domain::policy;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{
    AppState, AuthCtx, AuthPorts, BucketConfigUpdates, ObjectIO, PoolDecommissionControl,
    RemoteTargetAdministration, ReplicationStatsUpdates, SrDepsPorts, is_batch_job_unavailable,
    new_batch_job_submitter_with, new_iam_handle,
};
use s3lite_types::cmd::ObjectInfo;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_ctx::Ctx;
use s3lite_testkit::http_server::{HttpServer, Resp};

const EXPIRE_JOB: &str = "expire:\n  apiVersion: v1\n  bucket: docs\n  prefix: logs/\n  rules:\n    - type: object\n      name: \"*.tmp\"\n      olderThan: 24h\n";

fn listed(name: &str) -> ItemOrErr<ObjectInfo> {
    ItemOrErr { item: ObjectInfo { name: name.to_string(), ..Default::default() }, err: None }
}

async fn feed(items: Vec<ItemOrErr<ObjectInfo>>) -> tokio::sync::mpsc::Receiver<ItemOrErr<ObjectInfo>> {
    let (sender, receiver) = tokio::sync::mpsc::channel(items.len().max(1));
    for item in items {
        sender.send(item).await.unwrap();
    }
    receiver
}

#[test]
fn a_job_id_names_the_section_of_its_type() {
    for (id, replicate, key_rotate, expire) in [("replicate-1", true, false, false), ("keyrotate-1", false, true, false), ("expire-1", false, false, true), ("plain", false, false, false), ("-1", false, false, false)] {
        let request = batch_request_of_id(id).expect(id);
        assert_eq!((request.replicate.is_some(), request.key_rotate.is_some(), request.expire.is_some()), (replicate, key_rotate, expire), "{id}");
    }
    let unknown = batch_request_of_id("nonsense-1").err().expect("a type nobody knows");
    assert_eq!(unknown.to_string(), "job ID format unrecognized");
}

#[test]
fn a_replicate_definition_gets_the_snowball_defaults() {
    let job = parse_batch_job(b"replicate:\n  apiVersion: v1\n").expect("a definition with one section");
    let snowball = &job.replicate.expect("the section").source.snowball;
    assert_eq!((snowball.disable, snowball.batch, snowball.in_memory, snowball.compress, snowball.skip_errs), (Some(false), Some(100), Some(true), Some(false), Some(true)));
    assert_eq!(snowball.smaller_than.as_deref(), Some("5MiB"));
    let kept = parse_batch_job(b"replicate:\n  apiVersion: v1\n  source:\n    snowball:\n      batch: 7\n").expect("a definition with a snowball");
    assert_eq!(kept.replicate.expect("the section").source.snowball.batch, Some(7), "what the definition says stays");
}

#[test]
fn a_refused_submitter_is_denied_unless_the_service_is_unavailable() {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    *state.iam.iam_sys.write() = Some(new_iam_handle(AuthCtx::of(state)));
    let unavailable = new_batch_job_submitter_with(&AuthCtx::of(state), &crate::internal::auth::Credentials { access_key: "someone".to_string(), ..Default::default() }).err().expect("IAM is not up");
    assert!(is_batch_job_unavailable(&unavailable), "{unavailable}");
    assert_eq!(batch_authorization_error(&unavailable).http_status_code, 503);
    let denied = batch_authorization_error(&anyhow::anyhow!("the submitter may not list the bucket"));
    assert_eq!(denied.http_status_code, 403);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_status_of_a_job_knows_its_type_from_its_id() {
    let server = TestServer::start("batch-status-types").await;
    let mut statuses = Vec::new();
    for id in ["replicate-nojob", "keyrotate-nojob", "expire-nojob", "nonsense-nojob"] {
        statuses.push((id, server.get(&format!("/api/v1/batch/jobs/{id}/status")).await.status));
    }
    assert_eq!(statuses, [("replicate-nojob", 404), ("keyrotate-nojob", 404), ("expire-nojob", 404), ("nonsense-nojob", 500)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listing_skips_reports_and_what_cannot_be_loaded_and_filters_by_type() {
    let server = TestServer::start("batch-listing").await;
    server.make_bucket("docs").await;
    let started = server.post("/api/v1/batch/jobs", EXPIRE_JOB).await;
    assert_eq!(started.status, 200, "{}", started.text());
    let id = started.json()["id"].as_str().expect("the id of the job").to_string();
    let meta = server.objects().sys_dirs().meta().to_string();
    server.put_object(&meta, &format!("{BATCH_JOB_PREFIX}/corrupt"), b"this is not a job").await;
    let (ctx, objects) = (Ctx::background(), server.objects());
    let items = || vec![listed(&format!("{BATCH_JOB_REPORTS_PREFIX}/{id}")), listed(&format!("{BATCH_JOB_PREFIX}/nosuchjob")), listed(&format!("{BATCH_JOB_PREFIX}/corrupt")), listed(&format!("{BATCH_JOB_PREFIX}/{id}"))];
    for (job_type, expected) in [("", 1), ("expire", 1), ("replicate", 0)] {
        let jobs = collect_batch_jobs(&ctx, &objects, job_type, feed(items()).await).await.expect("the listing");
        assert_eq!(jobs.jobs.len(), expected, "{job_type:?}: {:?}", jobs.jobs);
    }
    let failing = vec![listed(&format!("{BATCH_JOB_PREFIX}/{id}")), ItemOrErr { item: ObjectInfo::default(), err: Some(anyhow::anyhow!("the listing broke")) }];
    let error = collect_batch_jobs(&ctx, &objects, "", feed(failing).await).await.err().expect("a listing that broke");
    assert_eq!(error.to_string(), "the listing broke");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_lost_its_drives_cannot_list_its_jobs() {
    let server = TestServer::start("batch-listing-lost").await;
    let drives: Vec<String> = server.app.infra.drives.snapshot().into_iter().flatten().map(|drive| drive.endpoint().path.clone()).collect();
    for drive in &drives {
        std::fs::remove_dir_all(drive).unwrap();
    }
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    let reply = server.get("/api/v1/batch/jobs").await;
    assert_eq!(reply.status / 100, 5, "{}", reply.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_that_cannot_be_read_is_not_described() {
    let server = TestServer::start("batch-describe-corrupt").await;
    let meta = server.objects().sys_dirs().meta().to_string();
    server.put_object(&meta, &format!("{BATCH_JOB_PREFIX}/corrupt"), b"this is not a job").await;
    let described = server.get("/api/v1/batch/jobs/corrupt").await;
    assert_eq!(described.status / 100, 5, "{}", described.text());
    let reported = server.get("/api/v1/batch/jobs/expire-corrupt/status").await;
    assert!(reported.status >= 400, "{}", reported.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_of_another_node_is_canceled_there() {
    let server = TestServer::start("batch-proxy").await;
    let node = HttpServer::start(|_, _| Resp::text(202, "canceled over there"));
    proxy_to(server.app, &node);
    let reply = server.delete("/api/v1/batch/jobs/expire-abc%3A0").await;
    assert_eq!((reply.status, reply.text().as_str()), (202, "canceled over there"));
    let received = node.requests();
    assert_eq!((received.len(), received[0].method.as_str(), received[0].path()), (1, "DELETE", "/api/v1/batch/jobs/expire-abc%3A0"), "{received:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_definition_that_is_too_large_or_not_allowed_is_refused() {
    let server = TestServer::start("batch-refused").await;
    server.make_bucket("docs").await;
    let large = server.post("/api/v1/batch/jobs", vec![b' '; (5 << 20) as usize]).await;
    assert_eq!(large.status, 400, "{}", large.text());
    assert_eq!(server.put("/api/v1/users/limited", r#"{"secretKey":"limited-secret-12","status":"enabled"}"#).await.status, 200);
    let policy = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["admin:StartBatchJob"]}]}"#;
    assert_eq!(server.put("/api/v1/policies/starter", policy).await.status, 200);
    assert_eq!(server.put("/api/v1/policy-mappings?policyName=starter&userOrGroup=limited&isGroup=false", "").await.status, 200);
    let denied = server.send(server.call("POST", "/api/v1/batch/jobs").body(EXPIRE_JOB).as_user("limited", "limited-secret-12")).await;
    assert_eq!(denied.status, 403, "the submitter may not list the bucket of the job: {}", denied.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_that_cannot_be_saved_is_not_started_and_one_that_cannot_be_removed_is_not_canceled() {
    use super::faulty_objects::FaultyObjects;
    let server = TestServer::start("batch-faulty").await;
    server.make_bucket("docs").await;
    let objects = FaultyObjects::install(server.app);
    let started = objects.sweep(|| server.post("/api/v1/batch/jobs", EXPIRE_JOB)).await;
    assert!(started.iter().any(|status| *status >= 400), "{started:?}");
    let ids = std::sync::Mutex::new(String::new());
    let start_one = || async {
        let reply = server.post("/api/v1/batch/jobs", EXPIRE_JOB).await;
        *ids.lock().unwrap() = reply.json()["id"].as_str().expect("the id").replace(':', "%3A");
    };
    let canceled = objects.sweep_after(start_one, || async { server.delete(&format!("/api/v1/batch/jobs/{}", ids.lock().unwrap().clone())).await }).await;
    assert!(canceled.iter().any(|status| *status >= 500), "{canceled:?}");
}
