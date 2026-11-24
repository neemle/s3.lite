//! The job pool and the job reports over storage that fails (a layer that fails the calls it is told to): the listings of the
//! reports and of the manifests, the cleanup that cannot remove a job, the workers that find nothing to run.
use crate::common::*;
use crate::prelude::*;
use crate::start_authorized::{expire_job, info_of};
use s3lite_ctx::Ctx;
use s3lite_testkit::faulty_objects::FaultyObjects;
use s3lite_testkit::services_server::TestServer;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

fn quick() -> impl Fn() -> Duration + Send + Sync {
    || Duration::from_millis(10)
}

fn pool_over(server: &TestServer, layer: Arc<dyn ObjectLayer>) -> Arc<BatchJobPool> {
    new_batch_job_pool(Ctx::background().child(), layer, 0, server.app)
}

async fn store_job(server: &TestServer, id: &str) {
    let mut request = expire_job(id, "bucket", Some(submitter_of(server, &root_credentials())));
    request.save(server.app, &Ctx::background(), &*server.objects()).await.expect("job");
}

fn owner_state(pool: &BatchJobPool, id: &str) -> Option<String> {
    pool.jmu.lock().job_owners.get(id).map(|owner| owner.state.clone())
}

async fn report_exists(server: &TestServer, path: &str) -> bool {
    read_config(&Ctx::background(), &server.objects(), path).await.is_ok()
}

/// Lets the cleanup of the reports scan `passes` times, then stops the pool.
async fn clean_up_passes(pool: &Arc<BatchJobPool>, passes: usize) {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let wait = move || {
        counter.fetch_add(1, Ordering::SeqCst);
        Duration::from_millis(10)
    };
    let cleaning = {
        let pool = pool.clone();
        tokio::spawn(async move { pool.cleanup_reports(&wait).await })
    };
    // the wait is asked for once before the first scan and once after each scan
    let scanned = tokio::time::timeout(Duration::from_secs(30), async {
        while calls.load(Ordering::SeqCst) <= passes {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    pool.ctx.cancel();
    cleaning.await.unwrap();
    assert!(scanned.is_ok(), "the cleanup scanned {passes} times");
}

fn old_done_report(id: &str) -> Vec<u8> {
    old_report(id, true)
}

fn old_report(id: &str, complete: bool) -> Vec<u8> {
    let info = BatchJobInfo {
        version: 1,
        job_id: id.into(),
        job_type: "expire".into(),
        complete,
        failed: !complete,
        last_update: s3lite_time::Timestamp::from_unix(s3lite_time::Timestamp::now().timestamp() - 5 * 24 * 3600, 0).unwrap(),
        ..Default::default()
    };
    let mut bytes = 1u16.to_le_bytes().to_vec();
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&info.marshal_msg(Vec::new()).unwrap());
    bytes
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_reports_that_cannot_be_listed_or_read_do_not_stop_the_metrics_and_an_empty_report_is_no_job() {
    let server = TestServer::start("tail-metrics").await;
    let ctx = Ctx::background();
    let faulty = FaultyObjects::install(server.app);
    let metrics = server.app.batch.job_metrics();

    faulty.fail("walk");
    assert!(metrics.init(&ctx, &*faulty).await.is_err(), "the reports cannot be listed");
    faulty.heal("walk");
    faulty.fail("walk_items");
    assert!(metrics.init(&ctx, &*faulty).await.is_err(), "a listing that breaks in its items");
    faulty.heal("walk_items");

    let api = server.objects();
    save_config(&ctx, &api, "batch-jobs/reports/empty/batch-expire.bin", b"").await.unwrap();
    metrics.init(&ctx, &*faulty).await.expect("an empty report is a report of no job, not an error");
    assert!(!metrics.metrics.read().contains_key("empty"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_cleanup_of_the_reports_waits_for_a_listing_that_fails_and_keeps_what_it_cannot_remove() {
    let server = TestServer::start("tail-cleanup").await;
    server.make_bucket("bucket").await;
    let ctx = Ctx::background();
    let api = server.objects();
    store_job(&server, "old-done").await;
    save_config(&ctx, &api, "batch-jobs/reports/old-done/batch-expire.bin", &old_done_report("old-done")).await.unwrap();
    let faulty = FaultyObjects::install(server.app);

    // the listing fails: nothing is removed
    faulty.fail("walk");
    clean_up_passes(&pool_over(&server, faulty.clone()), 2).await;
    faulty.heal("walk");
    assert!(report_exists(&server, "batch-jobs/reports/old-done/batch-expire.bin").await);

    // a listing that breaks in its items is skipped over
    faulty.fail("walk_items");
    clean_up_passes(&pool_over(&server, faulty.clone()), 2).await;
    faulty.heal("walk_items");
    assert!(report_exists(&server, "batch-jobs/reports/old-done/batch-expire.bin").await);

    // the job cannot be removed: its report stays, so that the job is never without its outcome
    faulty.fail("delete_object");
    clean_up_passes(&pool_over(&server, faulty.clone()), 2).await;
    faulty.heal("delete_object");
    assert!(report_exists(&server, "batch-jobs/reports/old-done/batch-expire.bin").await);
    assert!(report_exists(&server, "batch-jobs/old-done").await);

    clean_up_passes(&pool_over(&server, faulty.clone()), 2).await;
    assert!(!report_exists(&server, "batch-jobs/reports/old-done/batch-expire.bin").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_discovery_of_the_jobs_is_incomplete_while_the_listing_fails_and_goes_on_by_the_delay_of_the_retries() {
    let server = TestServer::start("tail-discovery").await;
    server.make_bucket("bucket").await;
    let ctx = Ctx::background();
    let api = server.objects();
    store_job(&server, "job-a").await;
    // a manifest that is empty
    save_config(&ctx, &api, "batch-jobs/empty", b"").await.unwrap();
    let faulty = FaultyObjects::install(server.app);
    let pool = pool_over(&server, faulty.clone());

    faulty.fail("walk_items");
    let mut admitted = HashSet::new();
    assert!(pool.resume_once(&mut admitted).await, "the items of the listing break");
    faulty.heal("walk_items");
    assert!(admitted.is_empty());

    // the first scan fails, the second one finds the job
    faulty.fail_nth(0);
    let delays = Arc::new(AtomicUsize::new(0));
    let counted = delays.clone();
    pool.resume_with(&quick(), &move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
        Duration::from_millis(10)
    })
    .await;
    assert_eq!(delays.load(Ordering::SeqCst), 1);
    assert!(pool.jmu.lock().discovery_done);
    assert_eq!(owner_state(&pool, "job-a").as_deref(), Some("queued"));
    assert!(owner_state(&pool, "empty").is_none(), "an empty manifest is no job and does not keep the discovery waiting");
    pool.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_that_is_stopped_while_the_manifests_are_found_admits_none_of_them() {
    let server = TestServer::start("tail-discovery-stopped").await;
    server.make_bucket("bucket").await;
    for index in 0..12 {
        store_job(&server, &format!("job-{index:02}")).await;
    }
    let faulty = FaultyObjects::install(server.app);
    // the walk goes on although its caller was told to stop
    faulty.fail("walk_detached");
    let pool = pool_over(&server, faulty.clone());
    pool.ctx.cancel();
    let mut admitted = HashSet::new();
    assert!(!pool.resume_once(&mut admitted).await, "a discovery that is stopped is not incomplete");
    assert!(admitted.is_empty(), "{admitted:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_of_this_node_is_queued_and_one_that_was_canceled_before_a_worker_took_it_is_not_run() {
    let server = TestServer::start("tail-workers").await;
    server.make_bucket("bucket").await;
    let pool = pool_over(&server, server.objects());
    let local = server.app.host_ports().node.proxy_endpoints();
    let index = get_proxy_endpoint_local_index(&local);
    store_job(&server, &format!("job-here:{index}")).await;
    let mut admitted = HashSet::new();
    assert!(!pool.resume_once(&mut admitted).await);
    assert_eq!(owner_state(&pool, &format!("job-here:{index}")).as_deref(), Some("queued"), "{admitted:?}");

    // canceled while it waits in the queue: the worker that takes it finds it no longer queued
    pool.queue_job(BatchJobRequest { id: "job-canceled".into(), ..Default::default() }).unwrap();
    pool.canceler("job-canceled", true).unwrap();
    pool.job_ch_rx.lock().await.close();
    pool.add_worker().await;
    assert_eq!(owner_state(&pool, "job-canceled").as_deref(), Some("canceled"));
    pool.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_report_that_cannot_be_saved_for_a_refused_job_pauses_it() {
    let server = TestServer::start("tail-refusal-save").await;
    server.make_bucket("bucket").await;
    let nobody = server.add_user("nobody", "nobody-secret-key", None).await;
    let job = expire_job("job-denied", "bucket", Some(submitter_of(&server, &nobody)));
    let mut info = info_of(&job);
    let faulty = FaultyObjects::install(server.app);
    faulty.fail("put_object");
    let (done, error) = info.start_authorized(server.app, &Ctx::background(), &*faulty, &job).await;
    assert!(done);
    assert!(error.is_some_and(|error| is_batch_job_unavailable(&error)), "the refusal could not be saved");
    assert!(info.refused());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resume_that_breaks_is_not_run_again_when_it_is_restarted_and_the_cleanup_goes_on() {
    let server = TestServer::start("tail-restart").await;
    let pool = pool_over(&server, server.objects());
    let asked = Arc::new(AtomicUsize::new(0));
    let counter = asked.clone();
    // the first wait is asked for by the resume, which breaks; the restart goes to the cleanup of the reports
    let wait: BatchRandomWait = Arc::new(move || {
        if counter.fetch_add(1, Ordering::SeqCst) == 0 {
            panic!("the resume breaks");
        }
        Duration::from_millis(10)
    });
    spawn_resume_and_cleanup(&pool, wait);
    let restarted = tokio::time::timeout(Duration::from_secs(60), async {
        while asked.load(Ordering::SeqCst) < 3 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    pool.ctx.cancel();
    assert!(restarted.is_ok(), "the cleanup of the reports runs after the restart");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_report_of_a_job_that_failed_long_ago_is_removed_with_its_job() {
    let server = TestServer::start("tail-cleanup-failed").await;
    server.make_bucket("bucket").await;
    let ctx = Ctx::background();
    let api = server.objects();
    store_job(&server, "old-failed").await;
    save_config(&ctx, &api, "batch-jobs/reports/old-failed/batch-expire.bin", &old_report("old-failed", false)).await.unwrap();
    clean_up_passes(&pool_over(&server, server.objects()), 2).await;
    assert!(!report_exists(&server, "batch-jobs/reports/old-failed/batch-expire.bin").await);
    assert!(!report_exists(&server, "batch-jobs/old-failed").await);
}
