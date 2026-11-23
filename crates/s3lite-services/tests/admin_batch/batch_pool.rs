//! Who owns a batch job on this node: queued, running, paused, canceled and finished jobs, and how a paused job comes
//! back. The pool has no workers here, so the tests move the jobs through the states themselves.
use s3lite_ctx::Ctx;
use anyhow::anyhow;
use s3lite_batch::batch_handlers::{BatchJobPool, BatchJobRequest, new_batch_job_pool};
use s3lite_batch::batch_retry::{batch_iam_ready, batch_unavailable};
use s3lite_service_core::cmd::AppState;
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
use s3lite_testkit::services_server::TestServer;
use std::sync::Arc;
use std::time::{Duration, Instant};

async fn pool_of(server: &TestServer) -> Arc<BatchJobPool> {
    new_batch_job_pool(Ctx::background().child(), server.objects(), 0, server.app)
}

fn request(id: &str) -> BatchJobRequest {
    BatchJobRequest { id: id.to_string(), ..Default::default() }
}

fn state_of(pool: &BatchJobPool, id: &str) -> Option<String> {
    pool.jmu.lock().job_owners.get(id).map(|owner| owner.state.clone())
}

fn queued(pool: &BatchJobPool, id: &str) -> Arc<BatchJobRequest> {
    pool.queue_job(request(id)).unwrap();
    pool.jmu.lock().job_owners.get(id).and_then(|owner| owner.req.clone()).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_is_owned_once_and_queued_for_a_worker() {
    let server = TestServer::start("bpool-queue").await;
    let pool = pool_of(&server).await;
    assert!(pool.queue_job(request("")).is_err(), "a job needs an id");

    let job = queued(&pool, "job-1");
    assert_eq!(state_of(&pool, "job-1").as_deref(), Some("queued"));
    // the same id again is a no-op: the first request stays the owner's
    pool.queue_job(request("job-1")).unwrap();
    assert!(Arc::ptr_eq(&job, &pool.jmu.lock().job_owners["job-1"].req.clone().unwrap()));
    assert!(pool.job_ch_rx.lock().await.try_recv().is_ok(), "the job was handed to the workers' queue");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_that_is_shut_down_takes_no_jobs() {
    let server = TestServer::start("bpool-down").await;
    let pool = pool_of(&server).await;
    pool.ctx.cancel();
    assert!(pool.queue_job(request("late")).is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_canceled_job_cannot_be_queued_again_and_its_context_ends() {
    let server = TestServer::start("bpool-cancel").await;
    let pool = pool_of(&server).await;
    let job = queued(&pool, "job-c");
    assert!(job.ctx.err().is_none());

    pool.canceler("job-c", false).unwrap();
    assert_eq!(state_of(&pool, "job-c").as_deref(), Some("queued"), "only a cancel request cancels");

    pool.canceler("job-c", true).unwrap();
    assert_eq!(state_of(&pool, "job-c").as_deref(), Some("canceled"));
    assert!(job.ctx.err().is_some());
    let refused = pool.queue_job(request("job-c")).unwrap_err();
    assert!(s3lite_ctx::is_canceled(&refused));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cancellation_before_discovery_ends_fences_a_job_this_node_does_not_know_yet() {
    let server = TestServer::start("bpool-fence").await;
    let pool = pool_of(&server).await;
    pool.canceler("unknown", true).unwrap();
    assert_eq!(state_of(&pool, "unknown").as_deref(), Some("canceled"));

    pool.finish_discovery();
    pool.canceler("unknown-later", true).unwrap();
    assert!(state_of(&pool, "unknown-later").is_none(), "after discovery nothing admits the id, so no record is kept");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_runs_once_and_only_as_the_request_that_owns_it() {
    let server = TestServer::start("bpool-begin").await;
    let pool = pool_of(&server).await;
    let job = queued(&pool, "job-b");
    let stranger = Arc::new(BatchJobRequest { id: "job-b".into(), ctx: Ctx::background().child(), ..Default::default() });
    let unknown = Arc::new(BatchJobRequest { id: "other".into(), ctx: Ctx::background().child(), ..Default::default() });

    assert!(!pool.begin_job(&unknown), "no owner");
    assert!(!pool.begin_job(&stranger), "another request than the owner's");
    assert!(pool.begin_job(&job));
    assert_eq!(state_of(&pool, "job-b").as_deref(), Some("running"));
    assert!(!pool.begin_job(&job), "already running");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_whose_context_ended_does_not_start() {
    let server = TestServer::start("bpool-begin-cancelled").await;
    let pool = pool_of(&server).await;
    let job = queued(&pool, "job-x");
    job.ctx.cancel();
    assert!(!pool.begin_job(&job));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finished_job_leaves_the_pool_or_a_marker_until_discovery_ends() {
    let server = TestServer::start("bpool-finish").await;
    let pool = pool_of(&server).await;
    let job = queued(&pool, "job-f");
    let stranger = Arc::new(BatchJobRequest { id: "job-f".into(), ctx: Ctx::background().child(), ..Default::default() });
    pool.finish_job(&Arc::new(request("nobody")), None);
    pool.finish_job(&job, None);
    assert_eq!(state_of(&pool, "job-f").as_deref(), Some("queued"), "a job that did not run is not finished");
    assert!(pool.begin_job(&job));
    pool.finish_job(&stranger, None);
    assert_eq!(state_of(&pool, "job-f").as_deref(), Some("running"), "only the owning request finishes the job");

    pool.finish_job(&job, None);
    assert_eq!(state_of(&pool, "job-f").as_deref(), Some("terminal"), "until discovery ended, a marker fences the manifest");
    assert!(job.ctx.err().is_some(), "the context of a finished job ends");
    pool.finish_discovery();
    assert!(state_of(&pool, "job-f").is_none());

    let later = queued(&pool, "job-g");
    assert!(pool.begin_job(&later));
    pool.finish_job(&later, None);
    assert!(state_of(&pool, "job-g").is_none(), "after discovery a finished job leaves no record");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_that_met_an_outage_is_paused_and_comes_back_when_due() {
    let server = TestServer::start("bpool-pause").await;
    let pool = pool_of(&server).await;
    let job = queued(&pool, "job-p");
    pool.job_ch_rx.lock().await.try_recv().unwrap();
    assert!(pool.begin_job(&job));
    let outage = batch_unavailable("reading", Some(anyhow!("disk gone"))).unwrap();
    pool.finish_job(&job, Some(&outage));
    assert_eq!(state_of(&pool, "job-p").as_deref(), Some("paused"));
    let (retries, due) = {
        let state = pool.jmu.lock();
        let owner = &state.job_owners["job-p"];
        (owner.retries, owner.due)
    };
    assert_eq!(retries, 1);
    assert!(due.unwrap() > Instant::now());

    // not due yet: nothing happens
    pool.retry_due(Instant::now());
    assert_eq!(state_of(&pool, "job-p").as_deref(), Some("paused"));
    // due: the job goes back to the workers' queue
    pool.retry_due(Instant::now() + Duration::from_secs(3600));
    assert_eq!(state_of(&pool, "job-p").as_deref(), Some("queued"));
    assert!(Arc::ptr_eq(&pool.job_ch_rx.lock().await.try_recv().unwrap(), &job));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_paused_job_of_a_canceled_context_or_a_stopped_pool_is_not_retried() {
    let server = TestServer::start("bpool-pause-stop").await;
    let pool = pool_of(&server).await;
    let job = queued(&pool, "job-s");
    assert!(pool.begin_job(&job));
    let outage = batch_unavailable("reading", Some(anyhow!("disk gone"))).unwrap();
    pool.finish_job(&job, Some(&outage));
    job.ctx.cancel();
    pool.retry_due(Instant::now() + Duration::from_secs(3600));
    assert_eq!(state_of(&pool, "job-s").as_deref(), Some("paused"));

    let other = queued(&pool, "job-t");
    assert!(pool.begin_job(&other));
    pool.finish_job(&other, Some(&outage));
    pool.ctx.cancel();
    pool.retry_due(Instant::now() + Duration::from_secs(3600));
    assert_eq!(state_of(&pool, "job-t").as_deref(), Some("paused"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_outage_while_the_pool_stops_ends_the_job_instead_of_pausing_it() {
    let server = TestServer::start("bpool-pause-down").await;
    let pool = pool_of(&server).await;
    let job = queued(&pool, "job-d");
    assert!(pool.begin_job(&job));
    pool.ctx.cancel();
    let outage = batch_unavailable("reading", Some(anyhow!("disk gone"))).unwrap();
    pool.finish_job(&job, Some(&outage));
    // the pool shut down: the job is not paused (it is fenced as terminal, or already forgotten once the startup discovery ended)
    assert_ne!(state_of(&pool, "job-d").as_deref(), Some("paused"));
    assert!(job.ctx.err().is_some(), "the context of the job ended");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_retry_loop_hands_due_jobs_back_until_the_pool_stops() {
    let server = TestServer::start("bpool-loop").await;
    let pool = pool_of(&server).await;
    let job = queued(&pool, "job-l");
    pool.job_ch_rx.lock().await.try_recv().unwrap();
    assert!(pool.begin_job(&job));
    let outage = batch_unavailable("reading", Some(anyhow!("disk gone"))).unwrap();
    pool.finish_job(&job, Some(&outage));
    pool.jmu.lock().job_owners.get_mut("job-l").unwrap().due = Some(Instant::now());
    let handed = tokio::time::timeout(Duration::from_secs(10), async {
        while state_of(&pool, "job-l").as_deref() != Some("queued") {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await;
    assert!(handed.is_ok(), "the retry loop of the pool queued the job again");
    pool.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn iam_is_ready_once_the_system_has_loaded_and_not_before() {
    let server = TestServer::start("bpool-iam").await;
    assert!(batch_iam_ready(&server.app.iam));
    let empty: &'static AppState = Box::leak(Box::new(AppState::new()));
    assert!(!batch_iam_ready(&empty.iam));
}
