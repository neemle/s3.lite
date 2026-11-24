//! What the batch code still owed: owners of the pool that carry no request, a node that is a proxy of its own cluster, the
//! start of a job while the authorization plugin is down, the jobs of every kind that are stored, and a version without an ID.
use crate::common::*;
use crate::prelude::*;
use crate::start_authorized::expire_job;
use s3lite_ctx::Ctx;
use s3lite_services::internal::auth;
use s3lite_testkit::http_server::{HttpServer, Resp};
use s3lite_testkit::services_server::TestServer;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

fn pool_of(server: &TestServer) -> Arc<BatchJobPool> {
    new_batch_job_pool(Ctx::background().child(), server.objects(), 0, server.app)
}

fn owner_state(pool: &BatchJobPool, id: &str) -> Option<String> {
    pool.jmu.lock().job_owners.get(id).map(|owner| owner.state.clone())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_owner_that_carries_no_request_is_not_finished_by_a_job_and_is_canceled_without_one() {
    let server = TestServer::start("gaps-owner-bare").await;
    let pool = pool_of(&server);
    pool.jmu.lock().job_owners.insert("job-bare".into(), BatchJobOwner { state: "running".into(), ..Default::default() });

    pool.finish_job(&Arc::new(BatchJobRequest { id: "job-bare".into(), ..Default::default() }), None);
    assert_eq!(owner_state(&pool, "job-bare").as_deref(), Some("running"), "a job is not the one that the owner stands for");

    pool.canceler("job-bare", true).unwrap();
    assert_eq!(owner_state(&pool, "job-bare").as_deref(), Some("canceled"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_job_whose_id_names_the_place_of_this_node_among_the_proxies_is_queued() {
    let server = TestServer::start("gaps-local-proxy").await;
    server.make_bucket("bucket").await;
    *server.app.cells.rt.proxy_endpoints.write() = vec![ProxyEndpoint { endpoint: Endpoint { is_local: true, ..Default::default() }, transport: None }];
    let mut request = expire_job("job-here:0", "bucket", Some(submitter_of(&server, &root_credentials())));
    request.save(server.app, &Ctx::background(), &*server.objects()).await.expect("job");
    let pool = pool_of(&server);

    assert!(!pool.resume_once(&mut HashSet::new()).await);

    assert_eq!(owner_state(&pool, "job-here:0").as_deref(), Some("queued"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_cannot_be_started_while_the_authorization_plugin_is_down() {
    let down = Arc::new(AtomicBool::new(false));
    let plugin = {
        let down = down.clone();
        HttpServer::start(move |_, _| if down.load(Ordering::SeqCst) { Resp::text(500, "the plugin is down") } else { Resp::json(200, &serde_json::json!({"result": true})) })
    };
    let server = TestServer::start_with_config("gaps-start-unavailable", &[format!("policy_plugin url={}", plugin.base())]).await;
    let starter = job_user(&server, "starter").await;
    let head = |credentials: &auth::Credentials| signed_head("POST", "/admin/v3/start-job", b"definition", (credentials.access_key.as_str(), credentials.secret_key.as_str(), credentials.session_token.as_str()), "s3");
    validate_batch_job_admin_req(server.app, &Ctx::background(), &head(&starter)).await.expect("the plugin allows the start");

    down.store(true, Ordering::SeqCst);
    let error = validate_batch_job_admin_req(server.app, &Ctx::background(), &head(&starter)).await.err().expect("an outage");

    assert_eq!((error.code.as_str(), error.http_status_code), ("ServiceUnavailable", 503));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_jobs_of_the_other_kinds_are_checked_when_they_are_stored() {
    let server = TestServer::start("gaps-save-kinds").await;
    server.make_bucket("bucket").await;
    let (ctx, api) = (Ctx::background(), server.objects());
    let mut replicate = BatchJobRequest { id: "job-replicate".into(), replicate: Some(BatchJobReplicateV1::default()), ..Default::default() };
    assert!(replicate.save(server.app, &ctx, &*api).await.is_err(), "a replication without a source and a target");
    let rotation = BatchJobKeyRotateV1 { api_version: "v1".into(), bucket: "bucket".into(), ..Default::default() };
    let mut rotate = BatchJobRequest { id: "job-rotate".into(), key_rotate: Some(rotation), ..Default::default() };
    assert!(s3lite_errkit::has(&rotate.save(server.app, &ctx, &*api).await.failure(), &EncryptionError::KMSNotConfigured));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_version_of_a_key_from_before_the_bucket_was_versioned_is_expired_by_its_name_null() {
    let server = TestServer::start("gaps-null-version").await;
    server.make_bucket("bucket").await;
    let (ctx, api) = (Ctx::background(), server.objects());
    server.put_object_with("bucket", "k", b"old", ObjectOptions::default()).await;
    let sys = server.app.buckets.bucket_metadata_sys.read().clone().unwrap();
    sys.update(&ctx, "bucket", BUCKET_VERSIONING_CONFIG, ENABLED_BUCKET_VERSIONING_CONFIG.clone()).await.unwrap();
    let newest = server.put_object_with("bucket", "k", b"new", ObjectOptions { versioned: true, ..Default::default() }).await.version_id;
    let expire = BatchJobExpire {
        api_version: "v1".into(),
        bucket: "bucket".into(),
        retry: BatchJobRetry { attempts: 2, delay: 1_000_000, ..Default::default() },
        rules: vec![BatchJobExpireFilter { type_: "object".into(), purge: BatchJobExpirePurge { retain_versions: 1, ..Default::default() }, ..Default::default() }],
        ..Default::default()
    };
    let job = BatchJobRequest { id: "gaps-null".into(), expire: Some(expire.clone()), submitter: Some(Arc::new(submitter_of(&server, &root_credentials()))), ..Default::default() };

    expire.start(&ctx, server.objects(), &job, server.app).await.unwrap();

    let holds = |version_id: String| {
        let api = api.clone();
        async move { api.get_object_info(&Ctx::background(), "bucket", "k", ObjectOptions { version_id, ..Default::default() }).await.is_ok() }
    };
    assert!(holds(newest).await);
    assert!(!holds(NULL_VERSION_ID.to_string()).await, "the null version is gone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_skips_a_job_that_was_canceled_in_the_queue_and_leaves_when_it_is_told_to() {
    let server = TestServer::start("gaps-worker-kill").await;
    let pool = pool_of(&server);
    // a job that fails when it runs: the worker logs the failure and finishes the job
    pool.queue_job(expire_job("job-failing", "no-such-bucket", Some(submitter_of(&server, &root_credentials())))).unwrap();
    pool.queue_job(BatchJobRequest { id: "job-canceled".into(), ..Default::default() }).unwrap();
    pool.canceler("job-canceled", true).unwrap();
    let worker = {
        let pool = pool.clone();
        tokio::spawn(async move { pool.add_worker().await })
    };
    // the job is taken from the queue and found canceled; then the worker is told to leave
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    pool.worker_kill_ch.send(()).await.unwrap();

    tokio::time::timeout(std::time::Duration::from_secs(30), worker).await.expect("the worker leaves").unwrap();
    assert_eq!(owner_state(&pool, "job-canceled").as_deref(), Some("canceled"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_whose_keys_cannot_make_credentials_is_refused() {
    let server = TestServer::start("gaps-short-keys").await;
    let iam = s3lite_services::cmd::iam_system(&server.app.iam);
    let options = NewServiceAccountOpts { access_key: "ab".into(), secret_key: "short".into(), ..Default::default() };
    assert!(iam.new_service_account(&Ctx::background(), "rootaccesskey", Vec::new(), options).await.is_err());
}
