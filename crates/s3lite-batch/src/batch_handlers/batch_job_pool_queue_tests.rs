//! Who owns a batch job between submission, the workers, and a cancellation.
#![warn(unused_must_use)]
use super::*;
use crate::batch_objects_tests::BatchObjects;
use crate::{AppState, BatchJobPoolState};
use s3lite_ctx::Ctx;
use std::time::Duration;

/// A pool built the way `new_batch_job_pool` builds one, without the supervised loops it starts.
/// The job channel is the same kind, only small enough for a test to fill.
fn pool(workers: i64, channel: usize) -> Arc<BatchJobPool> {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let (job_ch, job_ch_rx) = tokio::sync::mpsc::channel::<Arc<BatchJobRequest>>(channel);
    let (worker_kill_ch, worker_kill_rx) = tokio::sync::mpsc::channel::<()>(std::cmp::max(workers, 1) as usize);
    Arc::new(BatchJobPool {
        ctx: Ctx::background(),
        obj_layer: Arc::new(BatchObjects::default()),
        mu: parking_lot::Mutex::new(()),
        job_ch,
        job_ch_rx: Arc::new(tokio::sync::Mutex::new(job_ch_rx)),
        jmu: parking_lot::Mutex::new(BatchJobPoolState::default()),
        worker_kill_ch,
        worker_kill_rx: Arc::new(tokio::sync::Mutex::new(worker_kill_rx)),
        worker_size: std::sync::atomic::AtomicI64::new(0),
        app,
        host: app.host_ports(),
    })
}

fn job(id: &str) -> BatchJobRequest {
    BatchJobRequest { id: id.to_string(), ..Default::default() }
}

fn queued_manifests(pool: &BatchJobPool) -> Vec<String> {
    let mut channel = pool.job_ch_rx.try_lock().expect("no worker holds the channel in these tests");
    let mut ids = Vec::new();
    while let Ok(request) = channel.try_recv() {
        ids.push(request.id.clone());
    }
    ids
}

fn worker_count(pool: &BatchJobPool) -> i64 {
    pool.worker_size.load(std::sync::atomic::Ordering::SeqCst)
}

#[test]
fn a_job_without_an_id_is_refused_before_the_pool_owns_anything() {
    let pool = pool(0, 4);
    let error = pool.queue_job(job("")).expect_err("a manifest with no id cannot be owned");
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "the submission is a bad request");
    assert!(pool.jmu.lock().job_owners.is_empty(), "nothing was remembered for the refused job");
}

#[tokio::test]
async fn a_queued_job_is_owned_by_the_pool_and_handed_to_the_workers() {
    let pool = pool(0, 4);
    pool.queue_job(job("job-1")).expect("a named job is accepted");

    let state = pool.jmu.lock();
    let owner = &state.job_owners["job-1"];
    assert_eq!(owner.state, "queued", "the job waits for a worker");
    assert!(owner.req.is_some(), "the owner keeps the manifest a worker will take");
    assert_eq!(queued_manifests(&pool), vec!["job-1".to_string()], "the manifest itself went to the workers");
}

#[tokio::test]
async fn a_job_the_pool_already_owns_is_accepted_again_without_replacing_its_owner() {
    let pool = pool(0, 4);
    pool.queue_job(job("job-1")).expect("the first submission is accepted");
    let first = pool.jmu.lock().job_owners["job-1"].req.clone().expect("the first submission owns the job");

    pool.queue_job(job("job-1")).expect("the same job submitted twice is not an error");
    let state = pool.jmu.lock();
    assert_eq!(state.job_owners.len(), 1, "the job is still owned once");
    assert_eq!(state.job_owners["job-1"].state, "queued", "the running owner record was not rewritten");
    assert!(Arc::ptr_eq(state.job_owners["job-1"].req.as_ref().expect("still owned"), &first), "the same manifest is still the owned one");
    assert_eq!(queued_manifests(&pool), vec!["job-1".to_string()], "the duplicate was not queued a second time");
}

#[test]
fn a_job_whose_owner_was_canceled_is_refused_rather_than_queued_again() {
    let pool = pool(0, 4);
    pool.canceler("job-1", true).expect("a cancellation before discovery fences the id");

    let error = pool.queue_job(job("job-1")).expect_err("a fenced job cannot come back");
    assert!(s3lite_errkit::has(&error, &s3lite_ctx::CtxError::Canceled), "the answer is that the job was cancelled");
    assert_eq!(pool.jmu.lock().job_owners["job-1"].state, "canceled", "the fence stays where it was");
}

#[test]
fn a_job_submitted_when_the_channel_is_full_is_owned_as_paused() {
    let pool = pool(0, 2);
    pool.queue_job(job("job-1")).expect("the first job fits the channel");
    pool.queue_job(job("job-2")).expect("the second job fits the channel");
    pool.queue_job(job("job-3")).expect("a job that does not fit is still submitted");

    let state = pool.jmu.lock();
    assert_eq!(state.job_owners.len(), 3, "every submitted job has an owner");
    assert_eq!(state.job_owners["job-1"].state, "queued", "the jobs that fit are queued");
    assert_eq!(state.job_owners["job-3"].state, "paused", "the job that did not fit is owned as pending work");
    assert!(state.job_owners["job-3"].req.is_some(), "a paused job keeps its manifest so it is not ownerless");
}

#[test]
fn a_pool_whose_context_is_over_ends_the_submission_with_that_reason() {
    let pool = pool(0, 4);
    pool.ctx.cancel();

    let error = pool.queue_job(job("job-1")).expect_err("a pool that is going away takes no work");
    assert!(s3lite_errkit::has(&error, &s3lite_ctx::CtxError::Canceled), "the reason is the context of the pool");
    assert!(pool.jmu.lock().job_owners.is_empty(), "the refused job left no owner record");
}

#[test]
fn canceling_a_job_the_pool_owns_cancels_its_context_and_marks_it_canceled() {
    let pool = pool(0, 4);
    pool.queue_job(job("job-1")).expect("the job is owned");
    let request = pool.jmu.lock().job_owners["job-1"].req.clone().expect("the owned manifest");

    pool.canceler("job-1", true).expect("the pool can cancel a job it owns");
    assert!(request.ctx.err().is_some(), "the context the job works on was cancelled");

    let state = pool.jmu.lock();
    assert_eq!(state.job_owners["job-1"].state, "canceled", "the owner now records the cancellation");
    assert!(state.job_owners["job-1"].req.is_none(), "the pool lets go of the manifest it cancelled");
}

#[test]
fn a_worker_that_finished_a_job_does_not_mark_it_canceled() {
    let pool = pool(0, 4);
    pool.queue_job(job("job-1")).expect("the job is owned");

    pool.canceler("job-1", false).expect("the completion of a worker is not a cancellation");
    let state = pool.jmu.lock();
    assert_eq!(state.job_owners["job-1"].state, "queued", "the owner record of the job is left alone");
    assert!(state.job_owners["job-1"].req.is_some(), "the manifest is still owned");
}

#[test]
fn canceling_an_unknown_job_after_discovery_leaves_no_record() {
    let pool = pool(0, 4);
    pool.jmu.lock().discovery_done = true;

    pool.canceler("job-9", true).expect("an unknown id is not an error");
    assert!(pool.jmu.lock().job_owners.is_empty(), "nothing is remembered once discovery has admitted every id");
}

#[test]
fn canceling_an_unknown_job_before_discovery_fences_it() {
    let pool = pool(0, 4);
    pool.canceler("job-9", true).expect("an id discovery may still admit can be cancelled early");

    let state = pool.jmu.lock();
    assert_eq!(state.job_owners["job-9"].state, "canceled", "the early cancellation fences the id");
    assert!(state.job_owners["job-9"].req.is_none(), "there was no manifest to cancel");
}

#[tokio::test]
async fn the_pool_grows_and_shrinks_its_workers_on_request() {
    let pool = pool(0, 4);
    assert_eq!(worker_count(&pool), 0, "a pool built without workers has none");

    pool.resize_workers(3);
    assert_eq!(worker_count(&pool), 3, "the pool was asked for three workers");

    pool.resize_workers(1);
    assert_eq!(worker_count(&pool), 1, "the pool was asked back down to one worker");
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(worker_count(&pool), 1, "the workers that were asked to stop do not change the size again");

    pool.resize_workers(1);
    assert_eq!(worker_count(&pool), 1, "asking for the size the pool already has changes nothing");
}

#[test]
fn canceling_a_job_that_was_already_canceled_changes_nothing_a_second_time() {
    let pool = pool(0, 4);
    pool.queue_job(job("job-1")).expect("the job is owned");
    pool.canceler("job-1", true).expect("the first cancellation owns the job");

    pool.canceler("job-1", true).expect("a second cancellation is not an error");
    let state = pool.jmu.lock();
    assert_eq!(state.job_owners.len(), 1, "the job is still one record");
    assert_eq!(state.job_owners["job-1"].state, "canceled", "the record stays a cancellation");
    assert!(state.job_owners["job-1"].req.is_none(), "there is no manifest left to cancel a second time");
}