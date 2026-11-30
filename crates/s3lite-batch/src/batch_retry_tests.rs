//! How a batch job tells an outage from a denial, and what it does with each.
#![warn(unused_must_use)]
use super::*;

#[test]
fn an_outage_says_what_was_unavailable_and_keeps_the_error_under_it() {
    let inner = anyhow!("disk is not reachable");
    let refusal = batch_unavailable("object listing unavailable", Some(inner)).expect("an error is always turned into a refusal");
    assert_eq!(refusal.to_string(), "object listing unavailable: disk is not reachable");

    let typed = s3lite_errkit::find::<_, BatchJobUnavailableError>(&refusal).expect("the refusal keeps its type");
    assert_eq!(typed.reason, "object listing unavailable");
    let inner: &dyn std::error::Error = <BatchJobUnavailableError as std::error::Error>::source(&typed).expect("the outage stays reachable as the source");
    assert_eq!(inner.to_string(), "disk is not reachable");
}

#[test]
fn nothing_to_report_is_not_turned_into_a_refusal() {
    assert!(batch_unavailable("object listing unavailable", None).is_none(), "no error, no refusal");
}

#[test]
fn an_outage_that_is_already_classified_is_not_wrapped_twice() {
    let once = batch_unavailable("object listing unavailable", Some(anyhow!("disk is not reachable"))).unwrap();
    let twice = batch_unavailable("saving paused job", Some(once)).unwrap();
    assert_eq!(twice.to_string(), "object listing unavailable: disk is not reachable", "the first reason is the one that names what broke");
    assert!(is_batch_job_unavailable(&twice));
}

#[test]
fn a_listing_that_cannot_find_the_bucket_is_the_buckets_own_answer() {
    for missing in [anyhow!(StorageError::VolumeNotFound), anyhow!(StorageError::VolumeNotFound).context("the volume of the bucket is gone")] {
        let kept = batch_listing_error(missing).expect("a missing bucket is still an answer");
        assert!(is_err_bucket_not_found(&kept), "it is not reclassified as an outage");
        assert!(!is_batch_job_unavailable(&kept), "and it does not pause the job");
    }

    let broken = batch_listing_error(anyhow!("the listing walk failed")).unwrap();
    assert!(is_batch_job_unavailable(&broken), "any other listing failure pauses the job instead");
    assert_eq!(broken.to_string(), "object listing unavailable: the listing walk failed");
}

#[test]
fn a_denial_and_an_outage_both_stop_the_job_and_nothing_else_does() {
    let denial = anyhow::Error::new(BatchJobAuthzError { reason: "the submitter is gone".to_string() });
    assert!(is_batch_job_stopped(&denial), "an authorization refusal ends the job");
    assert!(is_batch_job_stopped(&batch_unavailable("object listing unavailable", Some(anyhow!("disk is not reachable"))).unwrap()));
    assert!(!is_batch_job_stopped(&anyhow!("a version could not be read")), "a plain failure is retried, not stopped");
}

#[test]
fn pausing_a_job_records_why_without_calling_it_a_failure() {
    let mut info = BatchJobInfo::default();
    info.complete = true;
    info.failed = true;
    info.pause(&anyhow!("object listing unavailable: disk is not reachable"));
    assert!(!info.complete && !info.failed, "a paused job is neither finished nor failed");
    assert_eq!(info.paused_reason, "object listing unavailable: disk is not reachable");
}

#[test]
fn an_explicit_denial_already_recorded_wins_over_a_transient_error() {
    let mut info = BatchJobInfo::default();
    info.failure_reason = "the credential that submitted the batch job is no longer valid".to_string();
    info.pause(&anyhow!("object listing unavailable: disk is not reachable"));
    assert!(info.paused_reason.is_empty(), "the denial stands as the reason the job stopped");
    assert_eq!(info.failure_reason, "the credential that submitted the batch job is no longer valid");
}

#[test]
fn the_wait_before_a_retry_grows_with_the_attempts_and_stops_growing_at_five() {
    for retries in 0u32..=6 {
        let capped = 30 * (1u32 << std::cmp::min(retries, 4)) as u64;
        for _ in 0..8 {
            let wait = batch_job_retry_delay(retries);
            assert!(wait >= Duration::from_secs(capped / 2) && wait < Duration::from_secs(capped + capped / 2), "attempt {retries} waits {wait:?}");
        }
    }

    let beyond = batch_job_retry_delay(9);
    assert!(beyond >= Duration::from_secs(240) && beyond < Duration::from_secs(720), "the delay is capped, not doubled forever: {beyond:?}");
}

#[test]
fn an_outage_that_stops_a_job_is_answered_to_the_submitter_as_unavailable() {
    let refusal = batch_unavailable("object listing unavailable", Some(anyhow!("disk is not reachable"))).unwrap();
    let answer = batch_service_unavailable(&refusal);
    assert_eq!(answer.code, "ServiceUnavailable");
    assert_eq!(answer.description, "object listing unavailable: disk is not reachable");
    assert_eq!(answer.http_status_code, http_status(::http::StatusCode::SERVICE_UNAVAILABLE));
}

#[test]
fn without_a_loaded_identity_store_no_batch_job_may_be_decided() {
    assert!(!batch_iam_ready(&IamState::new()), "an empty IAM slot is not a store that is ready to answer");
}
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

#[test]
fn a_job_the_pool_never_admitted_never_starts() {
    let pool = pool();
    let job = request("job-1");

    assert!(!pool.begin_job(&job), "the pool holds no record for this job");
    pool.finish_job(&job, None);
    assert!(pool.jmu.lock().job_owners.is_empty(), "finishing a job nobody owns changes nothing");
}

#[test]
fn only_the_request_that_was_queued_may_start_the_job() {
    let pool = pool();
    let queued = request("job-1");
    let same_id = request("job-1");
    admit(&pool, &queued, "queued");

    assert!(!pool.begin_job(&same_id), "a second request for the same job id is not the one that was queued");
    assert!(pool.begin_job(&queued), "the queued request starts");
    assert_eq!(pool.jmu.lock().job_owners["job-1"].state, "running");
    assert!(!pool.begin_job(&queued), "a running job is not started a second time");
}

#[test]
fn a_queued_request_the_submitter_gave_up_on_does_not_start() {
    let pool = pool();
    let job = request("job-1");
    admit(&pool, &job, "queued");
    job.ctx.cancel();

    assert!(!pool.begin_job(&job), "the request was cancelled while it waited in the queue");
    assert_eq!(pool.jmu.lock().job_owners["job-1"].state, "queued", "the record is left for the scheduler to retire");
}

#[test]
fn an_outage_pauses_a_running_job_and_schedules_a_later_attempt() {
    let pool = pool();
    let job = request("job-1");
    admit(&pool, &job, "running");

    let outage = batch_unavailable("IAM is not initialized", Some(anyhow!("the store is not ready"))).expect("an outage");
    pool.finish_job(&job, Some(&outage));

    let owners = pool.jmu.lock();
    let owner = &owners.job_owners["job-1"];
    assert_eq!(owner.state, "paused", "the job waits for another attempt instead of ending");
    assert_eq!(owner.retries, 1, "one attempt has been spent");
    assert!(owner.due.is_some(), "the next attempt has a time of its own");
    assert!(job.ctx.err().is_none(), "the request of a paused job is not cancelled: it is run again");
}

#[test]
fn a_denial_ends_a_running_job_and_cancels_its_request() {
    let pool = pool();
    let job = request("job-1");
    admit(&pool, &job, "running");

    pool.finish_job(&job, Some(&anyhow!("the credential that submitted the batch job is no longer valid")));
    assert!(job.ctx.err().is_some(), "a job that ended for good cancels its request, so a stale attempt stops");
    assert_eq!(pool.jmu.lock().job_owners["job-1"].state, "terminal", "the startup scan has not finished, so the marker stays");
}

#[test]
fn a_finished_job_is_forgotten_once_the_startup_scan_is_done() {
    let pool = pool();
    let job = request("job-1");
    admit(&pool, &job, "running");

    pool.finish_discovery();
    pool.finish_job(&job, None);
    assert!(pool.jmu.lock().job_owners.is_empty(), "no loaded manifest can re-admit a job that is over");
}

#[test]
fn finishing_the_scan_releases_only_the_terminal_markers() {
    let pool = pool();
    let terminal = request("job-1");
    let paused = request("job-2");
    admit(&pool, &terminal, "terminal");
    pool.jmu.lock().job_owners.insert(paused.id.clone(), BatchJobOwner { req: Some(paused.clone()), state: "paused".to_string(), due: Some(Instant::now()), ..Default::default() });

    pool.finish_discovery();

    let owners = pool.jmu.lock();
    assert!(owners.discovery_done, "the one startup discovery has returned");
    assert!(!owners.job_owners.contains_key("job-1"), "the terminal job is no longer fenced");
    assert_eq!(owners.job_owners["job-2"].state, "paused", "a job that still has an attempt coming keeps its ownership");
}

#[test]
fn a_paused_job_is_queued_again_only_once_its_wait_has_passed() {
    let pool = pool();
    let job = request("job-1");
    let due = Instant::now() + Duration::from_secs(30);
    pool.jmu.lock().job_owners.insert(job.id.clone(), BatchJobOwner { req: Some(job.clone()), state: "paused".to_string(), due: Some(due), retries: 1, ..Default::default() });

    pool.retry_due(Instant::now());
    assert_eq!(pool.jmu.lock().job_owners["job-1"].state, "paused", "the wait before the next attempt has not passed");

    pool.retry_due(due + Duration::from_millis(1));
    assert_eq!(pool.jmu.lock().job_owners["job-1"].state, "queued", "the wait has passed and the queue took the job");
}

#[test]
fn a_paused_job_the_submitter_gave_up_on_is_never_queued_again() {
    let pool = pool();
    let job = request("job-1");
    let due = Instant::now() - Duration::from_secs(1);
    pool.jmu.lock().job_owners.insert(job.id.clone(), BatchJobOwner { req: Some(job.clone()), state: "paused".to_string(), due: Some(due), ..Default::default() });
    job.ctx.cancel();

    pool.retry_due(Instant::now());
    assert_eq!(pool.jmu.lock().job_owners["job-1"].state, "paused", "its request is gone: the record waits for the scheduler");
}

#[test]
fn a_full_queue_leaves_a_paused_job_for_the_next_tick() {
    let pool = pool();
    let job = request("job-1");
    let due = Instant::now() - Duration::from_secs(1);
    pool.jmu.lock().job_owners.insert(job.id.clone(), BatchJobOwner { req: Some(job.clone()), state: "paused".to_string(), due: Some(due), ..Default::default() });
    for _ in 0..4 {
        pool.job_ch.try_send(request("other")).expect("the queue has four slots");
    }

    pool.retry_due(Instant::now());
    assert_eq!(pool.jmu.lock().job_owners["job-1"].state, "paused", "the handoff is nonblocking: the job is tried again on the next tick");
}

#[test]
fn a_pool_that_is_shutting_down_queues_nothing() {
    let pool = pool();
    let job = request("job-1");
    let due = Instant::now() - Duration::from_secs(1);
    pool.jmu.lock().job_owners.insert(job.id.clone(), BatchJobOwner { req: Some(job.clone()), state: "paused".to_string(), due: Some(due), ..Default::default() });
    pool.ctx.cancel();

    pool.retry_due(Instant::now());
    assert_eq!(pool.jmu.lock().job_owners["job-1"].state, "paused", "the pool stops admitting work when it is being shut down");
}

#[tokio::test]
async fn the_retry_loop_ticks_and_ends_with_the_pool() {
    let pool = Arc::new(pool());
    let running = {
        let pool = pool.clone();
        tokio::spawn(async move { pool.retry_loop().await; })
    };
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    pool.ctx.cancel();
    running.await.expect("the retry loop ends when the pool is cancelled");
}

#[tokio::test]
async fn a_paused_job_whose_state_cannot_be_saved_is_still_an_outage() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let store = Arc::new(BatchObjects::default());
    let job = Arc::new(BatchJobRequest { id: "job-1".to_string(), expire: Some(crate::BatchJobExpire { bucket: "photos".to_string(), ..Default::default() }), ..Default::default() });
    let mut info = BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), ..Default::default() };
    let path = info.get_job_report_path().expect("an expire job writes an expire report");
    store.bad_writes.lock().unwrap().insert(path);

    let outage = batch_unavailable("IAM is not initialized", Some(anyhow!("the store is not ready"))).expect("an outage");
    let error = info.save_paused(app, BatchRun { ctx: &Ctx::background(), api: &*store, job: &job }, outage).await.expect_err("the outage is handed back to the scheduler");

    assert!(is_batch_job_unavailable(&error), "a job that could not be saved stays an outage, not a failure: {error}");
    assert!(error.to_string().starts_with("saving paused job: IAM is not initialized: the store is not ready"), "the outage is kept and the failed save is joined onto it: {error}");
    assert!(error.to_string().contains("metadata write failed"), "the reason the state could not be written is part of the answer: {error}");
    assert_eq!(info.paused_reason, "IAM is not initialized: the store is not ready", "the in-memory state is paused even though it was not written");
}