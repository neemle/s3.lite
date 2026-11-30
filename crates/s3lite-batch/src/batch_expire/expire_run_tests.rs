//! The run of an expire job: the walk it makes, the batches its rules build, and how it settles the state of the job.
#![warn(unused_must_use)]
use super::*;
use crate::batch_expire::batch_job_expire_filter::BatchJobExpireFilter;
use crate::batch_expire::batch_job_expire_purge::BatchJobExpirePurge;
use crate::batch_expire::constants::{BATCH_JOB_EXPIRE_DELETED, BATCH_JOB_EXPIRE_OBJECT, EXPIRE_BATCH_SIZE};
use crate::batch_expire::expire_batcher::ExpireBatcher;
use crate::ItemOrErr;
use s3lite_time::Timestamp;
use crate::batch_expire::walk_end::WalkEnd;
use crate::batch_objects_tests::BatchObjects;
use crate::{BatchJobInfo, BatchJobInfoRef, BatchJobPrefix, BatchJobRetry, ObjectInfo, batch_unavailable};
use anyhow::anyhow;
use s3lite_ctx::Ctx;
use s3lite_service_core::cmd::BucketVersioningQueries;
use crate::is_err_bucket_not_found;
use std::sync::atomic::Ordering;
use std::time::Instant;
use tokio::sync::mpsc;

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

fn app() -> &'static AppState {
    let app = Box::leak(Box::new(AppState::new()));
    app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Versioning(versioning::Versioning::default()))));
    app
}

fn rule(kind: &str, retain: i64) -> BatchJobExpireFilter {
    BatchJobExpireFilter { type_: kind.to_string(), purge: BatchJobExpirePurge { retain_versions: retain, ..Default::default() }, ..Default::default() }
}

/// A job of one expire definition over `photos`, with the retry the test asks for.
fn expire_job(expire: BatchJobExpire) -> BatchJobRequest {
    BatchJobRequest { id: "job-1".to_string(), expire: Some(expire), ..Default::default() }
}

fn definition(rules: Vec<BatchJobExpireFilter>, prefixes: &[&str]) -> BatchJobExpire {
    BatchJobExpire { bucket: "photos".to_string(), prefix: BatchJobPrefix(prefixes.iter().map(|prefix| prefix.to_string()).collect()), rules, retry: BatchJobRetry { attempts: 1, delay: 1_000_000, ..Default::default() }, ..Default::default() }
}

/// One version of the walk: a key, whether it is the latest, and its age.
fn version(name: &str, latest: bool, marker: bool) -> ObjectInfo {
    ObjectInfo { name: name.to_string(), version_id: format!("v-{name}"), is_latest: latest, delete_marker: marker, mod_time: Timestamp::from_secs_nanos(1_500_000_000, 0), num_versions: 3, ..Default::default() }
}

struct Run {
    run: Arc<ExpireRun>,
    store: Arc<BatchObjects>,
    /// The workers of the run hold a raw pointer to it, so it never moves.
    info: &'static mut BatchJobInfo,
}

/// A run over the given listing, with the cursor an earlier run may have left.
async fn run_over(rules: Vec<BatchJobExpireFilter>, prefixes: &[&str], listed: Vec<ObjectInfo>, cursor: &str) -> Run {
    let job = expire_job(definition(rules, prefixes));
    let store = Arc::new(BatchObjects::default());
    *store.listed.lock().unwrap() = listed;
    let info: &'static mut BatchJobInfo = Box::leak(Box::new(BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), object: cursor.to_string(), ..Default::default() }));
    let ctx = Ctx::background();
    let run = Arc::new(ExpireRun::new(job.expire.as_ref().expect("an expire job"), ExpireLaunch { ctx: &ctx, api: store.clone(), job: &job, app: app(), info: BatchJobInfoRef(&mut *info) }).await.expect("a run of an expire job"));
    Run { run, store, info }
}

#[tokio::test]
async fn a_run_takes_the_retry_of_its_definition_and_the_cursor_of_the_job() {
    let job = expire_job(BatchJobExpire { bucket: "photos".to_string(), rules: vec![rule(BATCH_JOB_EXPIRE_OBJECT, 1)], ..Default::default() });
    let store = Arc::new(BatchObjects::default());
    let mut info = BatchJobInfo { job_id: "job-1".to_string(), object: "b.jpg".to_string(), ..Default::default() };
    let ctx = Ctx::background();
    let run = ExpireRun::new(job.expire.as_ref().expect("an expire job"), ExpireLaunch { ctx: &ctx, api: store, job: &job, app: app(), info: BatchJobInfoRef(&mut info) }).await.expect("a run of an expire job");

    assert_eq!(run.retry_attempts, BATCH_EXPIRE_JOB_DEFAULT_RETRIES, "a definition that asks for no retries takes the default of the server");
    assert_eq!(run.delay, BATCH_EXPIRE_JOB_DEFAULT_RETRY_DELAY);
    assert_eq!(run.resume_after, "b.jpg", "the run starts after the key an earlier run finished");
    assert!(run.worker_count >= 1, "the run has at least one expire worker");
    assert_eq!(run.persist_limit, Duration::from_secs(30), "a save of the job state may take half a minute");
    assert!(!run.walk_done.load(Ordering::SeqCst), "the walk has not reached its end yet");
    assert!(!run.versioning.prefix_enabled("a.jpg"), "a bucket the versioning system does not know is not versioned");
}

#[tokio::test]
async fn a_run_keeps_the_retry_its_definition_asks_for() {
    let mut expire = definition(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 1)], &[]);
    expire.retry = BatchJobRetry { attempts: 3, delay: 2_000_000_000, ..Default::default() };
    let job = expire_job(expire);
    let store = Arc::new(BatchObjects::default());
    let mut info = BatchJobInfo::default();
    let ctx = Ctx::background();
    let run = ExpireRun::new(job.expire.as_ref().expect("an expire job"), ExpireLaunch { ctx: &ctx, api: store, job: &job, app: app(), info: BatchJobInfoRef(&mut info) }).await.expect("a run of an expire job");

    assert_eq!(run.retry_attempts, 3);
    assert_eq!(run.delay, Duration::from_secs(2));
}

#[tokio::test]
async fn a_run_walks_each_of_its_prefixes_once_and_in_order() {
    let Run { run, store, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &["b/", "a/", "a/b/"], vec![version("a/x.jpg", true, false)], "").await;
    run.clone().execute().await.expect("the walk of two prefixes ends without an error");

    assert_eq!(*store.walks.lock().unwrap(), vec![("photos".to_string(), "a/".to_string()), ("photos".to_string(), "b/".to_string())], "the prefixes are walked in order and a prefix inside another is dropped");
}

#[tokio::test]
async fn a_job_that_does_not_record_who_submitted_it_is_refused_by_its_first_worker() {
    let Run { run, store, info, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[], vec![version("a.jpg", true, false)], "").await;
    run.clone().execute().await.expect("the run ends and settles what it learned");

    assert!(info.refused(), "the run refused the job: it cannot act as a submitter it does not know");
    assert!(info.failed && !info.complete, "a refused job did not finish");
    assert!(info.paused_reason.is_empty(), "a refusal is not an outage");
    assert_eq!(*store.deleted.lock().unwrap(), Vec::new(), "nothing was deleted");
    assert_eq!(info.object, "", "the cursor did not move past a version that was not expired");
    let path = info.get_job_report_path().expect("an expire job writes an expire report");
    assert!(store.documents.lock().unwrap().contains_key(&path), "the state of the run was saved in the meta volume");
}

#[tokio::test]
async fn a_walk_that_cannot_list_pauses_the_job_and_keeps_the_cursor() {
    let Run { run, store, info, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &["a/"], Vec::new(), "").await;
    *store.walk_error.lock().unwrap() = true;

    let error = run.clone().execute().await.expect_err("a listing that failed stops the run");
    assert!(is_batch_job_unavailable(&error), "a listing failure is an outage, not a decision: {error}");
    assert_eq!(info.paused_reason, "object listing unavailable: the walk of the meta volume failed");
    assert!(!info.failed && !info.complete, "a paused job is neither done nor failed");
    assert_eq!(info.object, "", "the cursor cannot move past what was not listed");
}

#[tokio::test]
async fn a_bucket_that_is_gone_fails_the_job() {
    let Run { run, store, info, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &["a/"], Vec::new(), "").await;
    *store.walk_missing_bucket.lock().unwrap() = true;

    let error = run.clone().execute().await.expect_err("the bucket of the job is not there");
    assert!(is_err_bucket_not_found(&error), "the run hands back the reason the walk failed: {error}");
    assert!(info.failed && !info.complete, "a job whose bucket is gone failed");
    assert!(info.paused_reason.is_empty(), "a missing bucket is not an outage");
}
/// The batches the batcher makes of `listed`, and how its walk ended.
async fn batches_of(run: &ExpireRun, listed: Vec<ObjectInfo>) -> (Vec<Vec<ExpireObjInfo>>, WalkEnd) {
    let (results_tx, results) = mpsc::channel(listed.len().max(1));
    for item in listed {
        results_tx.send(ItemOrErr { item, err: None }).await.expect("the batcher reads the listing");
    }
    drop(results_tx);
    let (batches_tx, mut batches_rx) = mpsc::channel(8);
    let walk_end = ExpireBatcher::new(run, batches_tx).collect(results, &run.ctx.child()).await;
    let mut batches = Vec::new();
    while let Some(batch) = batches_rx.recv().await {
        batches.push(batch);
    }
    (batches, walk_end)
}

#[tokio::test]
async fn the_versions_a_rule_retains_are_never_handed_to_a_worker() {
    let listed = vec![version("a.jpg", true, false), version("a.jpg", false, false), version("a.jpg", false, false)];
    let Run { run, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 2)], &[], listed.clone(), "").await;
    let (batches, walk_end) = batches_of(&run, listed).await;

    assert!(!walk_end.failed && walk_end.listing_error.is_none(), "the walk reached its end");
    assert!(run.walk_done.load(Ordering::SeqCst), "the run knows the walk ended, so its last key is complete");
    assert_eq!(batches.len(), 1, "one key makes one batch");
    assert_eq!(batches[0].iter().map(|entry| entry.version_id.as_str()).collect::<Vec<_>>(), vec!["v-a.jpg"], "the two newest versions are retained, the third is expired");
    assert!(!batches[0][0].expire_all, "a rule that retains versions expires them one by one");
}

#[tokio::test]
async fn a_rule_that_retains_nothing_asks_for_one_purge_of_the_key() {
    let listed = vec![version("a.jpg", true, false), version("a.jpg", false, false), ObjectInfo { name: "a.jpg".to_string(), delete_marker: true, mod_time: Timestamp::from_secs_nanos(1_500_000_000, 0), ..Default::default() }];
    let Run { run, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[], listed.clone(), "").await;
    let (batches, _) = batches_of(&run, listed).await;

    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].len(), 1, "the other versions of the key need no entry of their own");
    assert!(batches[0][0].is_latest && batches[0][0].expire_all, "the version the walk matched purges the whole key");
    assert_eq!(batches[0][0].delete_marker_count, 1, "the purge is told how many markers the key holds");
}

#[tokio::test]
async fn a_version_whose_key_was_not_listed_as_latest_is_left_to_a_later_run() {
    let listed = vec![version("b.jpg", false, false)];
    let Run { run, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[], listed.clone(), "").await;
    let (batches, _) = batches_of(&run, listed).await;

    assert!(batches.is_empty(), "a run that never saw the latest version of a key cannot decide about it");
}

#[tokio::test]
async fn a_version_no_rule_of_the_job_matches_makes_no_work() {
    let listed = vec![version("a.jpg", true, false)];
    let Run { run, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_DELETED, 0)], &[], listed.clone(), "").await;
    let (batches, _) = batches_of(&run, listed).await;

    assert!(batches.is_empty(), "a rule for deleted versions matches no object version");
}

#[tokio::test]
async fn a_key_holding_more_than_a_batch_of_versions_is_sent_as_it_ends() {
    let mut listed = vec![version("a.jpg", true, false)];
    listed.extend((0..11).map(|_| version("a.jpg", false, false)));
    let Run { run, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 1)], &[], listed.clone(), "").await;
    let (batches, _) = batches_of(&run, listed).await;

    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].len(), EXPIRE_BATCH_SIZE + 1, "the batch is sent when it grows past the batch size, not one by one");
}

#[tokio::test]
async fn a_run_hands_a_key_the_earlier_run_finished_to_nobody() {
    let listed = vec![version("a.jpg", true, false), version("b.jpg", true, false)];
    let Run { run, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[], listed.clone(), "a.jpg").await;
    let (batches, _) = batches_of(&run, listed).await;

    assert_eq!(batches.iter().flatten().count(), 1, "the key before the cursor is done");
    assert_eq!(batches[0][0].name, "b.jpg");
}

#[tokio::test]
async fn a_listing_that_fails_midway_ends_the_walk_with_the_reason_it_failed() {
    let Run { run, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[], Vec::new(), "").await;
    let (results_tx, results) = mpsc::channel(2);
    results_tx.send(ItemOrErr { item: version("a.jpg", true, false), err: None }).await.expect("the batcher reads the listing");
    results_tx.send(ItemOrErr { item: ObjectInfo::default(), err: Some(anyhow!("a drive is down")) }).await.expect("and its failure");
    drop(results_tx);
    let (batches_tx, mut batches_rx) = mpsc::channel(4);
    let walk_end = ExpireBatcher::new(&run, batches_tx).collect(results, &run.ctx.child()).await;

    assert!(walk_end.failed, "the walk did not reach its end");
    assert_eq!(walk_end.listing_error.expect("the run keeps the reason to report it").to_string(), "object listing unavailable: a drive is down");
    assert!(!run.walk_done.load(Ordering::SeqCst), "the last key of a failed walk is not known to be complete");

    let mut sent = Vec::new();
    while let Some(batch) = batches_rx.recv().await {
        sent.push(batch);
    }
    assert_eq!(sent.iter().flatten().map(|entry| entry.name.as_str()).collect::<Vec<_>>(), vec!["a.jpg"], "the versions listed before the failure are still handed to a worker; only what came after it is left to a later run");
}

#[tokio::test]
async fn the_state_of_a_run_is_saved_under_a_context_of_its_own() {
    let Run { run, store, info } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[], vec![version("a.jpg", true, false)], "").await;
    let path = info.get_job_report_path().expect("an expire job writes an expire report");

    run.persist(Duration::ZERO).await;
    assert!(store.documents.lock().unwrap().contains_key(&path), "the run saved its state even though its own context is not the one that saves");

    store.bad_writes.lock().unwrap().insert(path.clone());
    run.persist(Duration::ZERO).await;
    assert!(!run.ctx.is_cancelled(), "a state that cannot be saved is logged, it does not end the run");
}

#[tokio::test]
async fn the_workers_wait_for_the_gap_the_config_asks_for_between_batches() {
    let Run { run, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[], Vec::new(), "").await;
    run.app.batch.batch_config.write().expiration_workers_wait = Duration::from_millis(20);

    let started = Instant::now();
    run.wait_between_batches(0).await;
    assert!(started.elapsed() < Duration::from_millis(10), "the first batch of a run is not waited for");

    run.wait_between_batches(1).await;
    assert!(started.elapsed() >= Duration::from_millis(20), "the next batch waits for the gap the config asks for");

    run.app.batch.batch_config.write().expiration_workers_wait = Duration::ZERO;
    let started = Instant::now();
    run.wait_between_batches(2).await;
    assert!(started.elapsed() < Duration::from_millis(10), "a server configured without a gap does not wait");
}

#[tokio::test]
async fn a_run_that_refuses_gives_up_on_its_context_and_marks_its_outcome() {
    let Run { run, info, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[], vec![version("a.jpg", true, false)], "").await;
    assert!(run.ensure_running().is_ok());

    run.refuse(anyhow!("the credential that submitted the batch job has changed since submission; submit it again"));
    assert!(info.refused(), "the reason of the refusal is recorded before the run stops");
    assert!(run.ensure_running().is_err(), "the workers of a refused run stop at once");

    run.mark_outcome(info.refused());
    assert!(info.failed && !info.complete, "a refused run did not finish");
}

#[tokio::test]
async fn an_outage_pauses_the_job_and_saves_it_without_calling_it_a_failure() {
    let Run { run, store, info, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[], vec![version("a.jpg", true, false)], "").await;

    run.refuse(batch_unavailable("IAM is not initialized", Some(anyhow!("the store is not ready"))).expect("an unavailable dependency"));
    assert!(!info.refused(), "an outage is not a decision about the job");
    assert_eq!(info.paused_reason, "IAM is not initialized: the store is not ready");
    assert!(run.ensure_running().is_err(), "the workers of a run that stopped for an outage stop at once");

    let error = run.settle(WalkEnd::default()).await.expect_err("a run that stopped for an outage hands the outage back");
    assert!(is_batch_job_unavailable(&error), "the outage keeps its kind for whoever starts the job again: {error}");
    assert!(!info.failed && !info.complete, "a paused job is neither done nor failed");
    let path = info.get_job_report_path().expect("an expire job writes an expire report");
    assert!(store.documents.lock().unwrap().contains_key(&path), "the paused state of the job was saved in the meta volume");
}