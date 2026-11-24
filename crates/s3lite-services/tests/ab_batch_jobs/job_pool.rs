//! The batch job pool beyond its ownership states (tests/admin_batch/batch_pool.rs): finding the stored jobs at start-up, the
//! workers that run them, and the cleanup of old reports.
use crate::common::*;
use crate::prelude::*;
use crate::start_authorized::expire_job;
use s3lite_ctx::Ctx;
use s3lite_testkit::services_server::TestServer;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

fn pool_of(server: &TestServer, workers: i64) -> Arc<BatchJobPool> {
    new_batch_job_pool(Ctx::background().child(), server.objects(), workers, server.app)
}

fn quick() -> impl Fn() -> Duration + Send + Sync {
    || Duration::from_millis(20)
}

async fn store_job(server: &TestServer, id: &str) {
    let mut request = expire_job(id, "bucket", Some(submitter_of(server, &root_credentials())));
    request.save(server.app, &Ctx::background(), &*server.objects()).await.expect("job");
}

fn owner_state(pool: &BatchJobPool, id: &str) -> Option<String> {
    pool.jmu.lock().job_owners.get(id).map(|owner| owner.state.clone())
}

async fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    let waited = tokio::time::timeout(Duration::from_secs(30), async {
        while !ready() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    assert!(waited.is_ok(), "gave up waiting for {what}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_jobs_found_at_start_up_are_queued_once_and_what_is_not_a_job_is_left_alone() {
    let server = TestServer::start("pool-resume-once").await;
    server.make_bucket("bucket").await;
    let ctx = Ctx::background();
    let api = server.objects();
    store_job(&server, "job-a").await;
    store_job(&server, "job-b").await;
    store_job(&server, "job-elsewhere:5").await;
    save_config(&ctx, &api, "batch-jobs/not-a-manifest", b"this is no manifest").await.unwrap();
    let mut report = expire_job("job-a", "bucket", None);
    report.expire = Some(BatchJobExpire::default());
    let mut info = BatchJobInfo { job_id: "job-a".into(), job_type: "expire".into(), ..Default::default() };
    info.update_after(&ctx, &*api, Duration::ZERO, &report).await.unwrap();

    let pool = pool_of(&server, 0);
    let mut admitted = HashSet::new();
    assert!(!pool.resume_once(&mut admitted).await, "the discovery is complete");
    assert_eq!(owner_state(&pool, "job-a").as_deref(), Some("queued"));
    assert_eq!(owner_state(&pool, "job-b").as_deref(), Some("queued"));
    assert!(owner_state(&pool, "job-elsewhere:5").is_none(), "the job of another node is not ours");
    assert!(admitted.contains("batch-jobs/job-a") && admitted.len() == 2, "{admitted:?}");
    assert!(owner_state(&pool, "reports").is_none(), "the reports are no jobs");

    // a second scan does not queue a job that was admitted
    let before = pool.job_ch_rx.lock().await.len();
    assert!(!pool.resume_once(&mut admitted).await);
    assert_eq!(pool.job_ch_rx.lock().await.len(), before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_canceled_job_is_not_queued_again_by_the_discovery() {
    let server = TestServer::start("pool-resume-canceled").await;
    server.make_bucket("bucket").await;
    store_job(&server, "job-stopped").await;
    let pool = pool_of(&server, 0);
    pool.canceler("job-stopped", true).unwrap();
    let mut admitted = HashSet::new();
    assert!(!pool.resume_once(&mut admitted).await);
    assert_eq!(owner_state(&pool, "job-stopped").as_deref(), Some("canceled"));
    assert!(admitted.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_discovery_ends_when_nothing_is_incomplete_or_the_pool_stops() {
    let server = TestServer::start("pool-resume-loop").await;
    server.make_bucket("bucket").await;
    store_job(&server, "job-loop").await;
    let pool = pool_of(&server, 0);
    pool.resume(&quick()).await;
    assert!(pool.jmu.lock().discovery_done);
    assert_eq!(owner_state(&pool, "job-loop").as_deref(), Some("queued"));

    let stopped = pool_of(&server, 0);
    stopped.ctx.cancel();
    stopped.resume(&|| Duration::from_secs(3600)).await;
    assert!(stopped.jmu.lock().discovery_done);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_workers_of_the_pool_run_each_kind_of_job_and_a_job_of_no_kind_ends_at_once() {
    let server = TestServer::start("pool-workers").await;
    server.make_bucket("bucket").await;
    server.put_object("bucket", "a.log", b"log").await;
    let pool = pool_of(&server, 2);
    let submitter = submitter_of(&server, &root_credentials());

    let mut expire = expire_job("w-expire", "bucket", Some(submitter.clone()));
    expire.expire = Some(BatchJobExpire { api_version: "v1".into(), bucket: "bucket".into(), rules: vec![BatchJobExpireFilter { type_: "object".into(), name: "*.log".into(), ..Default::default() }], ..Default::default() });
    pool.queue_job(expire).unwrap();
    let rotate = BatchJobRequest { id: "w-rotate".into(), key_rotate: Some(BatchJobKeyRotateV1 { api_version: "v1".into(), bucket: "bucket".into(), ..Default::default() }), submitter: Some(Arc::new(submitter.clone())), ..Default::default() };
    pool.queue_job(rotate).unwrap();
    pool.queue_job(BatchJobRequest { id: "w-nothing".into(), submitter: Some(Arc::new(submitter)), ..Default::default() }).unwrap();

    wait_for("the jobs to finish", || ["w-expire", "w-rotate", "w-nothing"].iter().all(|id| owner_state(&pool, id).as_deref() != Some("queued") && owner_state(&pool, id).as_deref() != Some("running"))).await;
    assert!(server.objects().get_object_info(&Ctx::background(), "bucket", "a.log", ObjectOptions::default()).await.is_err(), "the expire job removed the object");
    pool.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_number_of_workers_follows_the_size_asked_for() {
    let server = TestServer::start("pool-resize").await;
    let pool = pool_of(&server, 3);
    assert_eq!(pool.worker_size.load(std::sync::atomic::Ordering::SeqCst), 3);
    pool.resize_workers(1);
    assert_eq!(pool.worker_size.load(std::sync::atomic::Ordering::SeqCst), 1);
    pool.resize_workers(4);
    assert_eq!(pool.worker_size.load(std::sync::atomic::Ordering::SeqCst), 4);
    // the workers that were told to leave do
    wait_for("a worker to leave", || pool.worker_kill_ch.capacity() == pool.worker_kill_ch.max_capacity()).await;
    pool.ctx.cancel();
}

fn old_report(id: &str, complete: bool, age: Duration) -> Vec<u8> {
    let info = BatchJobInfo {
        version: 1,
        job_id: id.into(),
        job_type: "expire".into(),
        complete,
        last_update: s3lite_time::Timestamp::from_unix(s3lite_time::Timestamp::now().timestamp() - age.as_secs() as i64, 0).unwrap(),
        ..Default::default()
    };
    let mut bytes = 1u16.to_le_bytes().to_vec();
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&info.marshal_msg(Vec::new()).unwrap());
    bytes
}

/// Waits (up to 30 s) until the cleanup has removed the report of the old job and the one without an ID.
async fn old_reports_are_removed_in_time(ctx: &Ctx, api: &Arc<dyn ObjectLayer>) -> bool {
    let removed = tokio::time::timeout(Duration::from_secs(30), async {
        while read_config(ctx, api, "batch-jobs/reports/old-done/batch-expire.bin").await.is_ok() || read_config(ctx, api, "batch-jobs/reports/nameless/batch-expire.bin").await.is_ok() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    removed.is_ok()
}

/// Runs the cleanup of the reports of a pool without workers until it has removed the old ones, then stops the pool.
async fn clean_up_until_the_old_reports_are_gone(server: &TestServer, ctx: &Ctx, api: &Arc<dyn ObjectLayer>) {
    let pool = pool_of(server, 0);
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = asked.clone();
    let wait = move || {
        counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Duration::from_millis(20)
    };
    let cleaning = {
        let pool = pool.clone();
        tokio::spawn(async move { pool.cleanup_reports(&wait).await })
    };
    assert!(old_reports_are_removed_in_time(ctx, api).await, "the cleanup removed the old reports");
    // the wait is asked for after each scan: the scan that removed them went through the other reports as well
    let before = asked.load(std::sync::atomic::Ordering::SeqCst);
    while asked.load(std::sync::atomic::Ordering::SeqCst) <= before {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    pool.ctx.cancel();
    cleaning.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_reports_of_jobs_that_finished_long_ago_are_removed_with_their_jobs() {
    let server = TestServer::start("pool-cleanup").await;
    server.make_bucket("bucket").await;
    let ctx = Ctx::background();
    let api = server.objects();
    let long_ago = Duration::from_secs(5 * 24 * 3600);
    for id in ["old-done", "old-running", "recent-done"] {
        store_job(&server, id).await;
    }
    save_config(&ctx, &api, "batch-jobs/reports/old-done/batch-expire.bin", &old_report("old-done", true, long_ago)).await.unwrap();
    save_config(&ctx, &api, "batch-jobs/reports/old-running/batch-expire.bin", &old_report("old-running", false, long_ago)).await.unwrap();
    save_config(&ctx, &api, "batch-jobs/reports/recent-done/batch-expire.bin", &old_report("recent-done", true, Duration::from_secs(60))).await.unwrap();
    save_config(&ctx, &api, "batch-jobs/reports/unreadable/batch-expire.bin", b"garbage that is no report").await.unwrap();
    // the report of a job without an ID has no job to remove, and is removed alone
    save_config(&ctx, &api, "batch-jobs/reports/nameless/batch-expire.bin", &old_report("", true, long_ago)).await.unwrap();

    clean_up_until_the_old_reports_are_gone(&server, &ctx, &api).await;

    let exists = |path: &'static str| {
        let api = server.objects();
        let ctx = ctx.clone();
        async move { read_config(&ctx, &api, path).await.is_ok() }
    };
    assert!(!exists("batch-jobs/old-done").await, "the job of the old report is removed first");
    assert!(exists("batch-jobs/old-running").await && exists("batch-jobs/reports/old-running/batch-expire.bin").await);
    assert!(exists("batch-jobs/recent-done").await && exists("batch-jobs/reports/recent-done/batch-expire.bin").await);
    assert!(exists("batch-jobs/reports/unreadable/batch-expire.bin").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn drives_that_cannot_list_leave_the_discovery_incomplete_and_the_cleanup_waiting() {
    let (server, faults) = TestServer::start_faulty("pool-no-drives").await;
    server.make_bucket("bucket").await;
    store_job(&server, "job-a").await;
    for drive in 0..4 {
        faults.inject(s3lite_testkit::drive_faults::Rule::failing(s3lite_testkit::drive_faults::Op::DiskInfo, drive));
    }
    let pool = pool_of(&server, 0);

    let mut admitted = HashSet::new();
    assert!(pool.resume_once(&mut admitted).await, "the discovery could not list");
    assert!(admitted.is_empty());

    let cleaning = {
        let pool = pool.clone();
        tokio::spawn(async move { pool.cleanup_reports(&quick()).await })
    };
    tokio::time::sleep(Duration::from_millis(400)).await;
    pool.ctx.cancel();
    cleaning.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_that_does_not_fit_the_queue_is_paused_and_waits_for_room() {
    let server = TestServer::start("pool-full").await;
    let pool = pool_of(&server, 0);
    for index in 0..10_001 {
        pool.queue_job(BatchJobRequest { id: format!("job-{index}"), ..Default::default() }).unwrap();
    }
    assert_eq!(owner_state(&pool, "job-10000").as_deref(), Some("paused"));

    pool.retry_due(std::time::Instant::now());

    assert_eq!(owner_state(&pool, "job-10000").as_deref(), Some("paused"), "there is no room yet");
    pool.ctx.cancel();
}
