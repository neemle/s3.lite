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
use tokio_util::sync::CancellationToken;
use crate::BatchJobNotification;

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
    info: BatchJobInfoRef,
}

/// A run over the given listing, with the cursor an earlier run may have left.
async fn run_over(rules: Vec<BatchJobExpireFilter>, prefixes: &[&str], listed: Vec<ObjectInfo>, cursor: &str) -> Run {
    let ctx = Ctx::background();
    run_under(&ctx, rules, prefixes, listed, cursor).await
}

/// A run started inside `parent`: the context the server handed to the job, which the run inherits.
async fn run_under(parent: &Ctx, rules: Vec<BatchJobExpireFilter>, prefixes: &[&str], listed: Vec<ObjectInfo>, cursor: &str) -> Run {
    let job = expire_job(definition(rules, prefixes));
    let store = Arc::new(BatchObjects::default());
    *store.listed.lock().unwrap() = listed;
    let info = BatchJobInfoRef::new(BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), object: cursor.to_string(), ..Default::default() });
    let run = Arc::new(ExpireRun::new(job.expire.as_ref().expect("an expire job"), ExpireLaunch { ctx: parent, api: store.clone(), job: &job, app: app(), info: info.clone() }).await.expect("a run of an expire job"));
    Run { run, store, info }
}

#[tokio::test]
async fn a_run_takes_the_retry_of_its_definition_and_the_cursor_of_the_job() {
    let job = expire_job(BatchJobExpire { bucket: "photos".to_string(), rules: vec![rule(BATCH_JOB_EXPIRE_OBJECT, 1)], ..Default::default() });
    let store = Arc::new(BatchObjects::default());
    let info = BatchJobInfoRef::new(BatchJobInfo { job_id: "job-1".to_string(), object: "b.jpg".to_string(), ..Default::default() });
    let ctx = Ctx::background();
    let run = ExpireRun::new(job.expire.as_ref().expect("an expire job"), ExpireLaunch { ctx: &ctx, api: store, job: &job, app: app(), info: info.clone() }).await.expect("a run of an expire job");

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
    let info = BatchJobInfoRef::new(BatchJobInfo::default());
    let ctx = Ctx::background();
    let run = ExpireRun::new(job.expire.as_ref().expect("an expire job"), ExpireLaunch { ctx: &ctx, api: store, job: &job, app: app(), info: info.clone() }).await.expect("a run of an expire job");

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

    assert!(info.read().refused(), "the run refused the job: it cannot act as a submitter it does not know");
    assert!(info.read().failed && !info.read().complete, "a refused job did not finish");
    assert!(info.read().paused_reason.is_empty(), "a refusal is not an outage");
    assert_eq!(*store.deleted.lock().unwrap(), Vec::new(), "nothing was deleted");
    assert_eq!(info.read().object, "", "the cursor did not move past a version that was not expired");
    let path = info.read().get_job_report_path().expect("an expire job writes an expire report");
    assert!(store.documents.lock().unwrap().contains_key(&path), "the state of the run was saved in the meta volume");
}

#[tokio::test]
async fn a_walk_that_cannot_list_pauses_the_job_and_keeps_the_cursor() {
    let Run { run, store, info, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &["a/"], Vec::new(), "").await;
    *store.walk_error.lock().unwrap() = true;

    let error = run.clone().execute().await.expect_err("a listing that failed stops the run");
    assert!(is_batch_job_unavailable(&error), "a listing failure is an outage, not a decision: {error}");
    assert_eq!(info.read().paused_reason, "object listing unavailable: the walk of the meta volume failed");
    assert!(!info.read().failed && !info.read().complete, "a paused job is neither done nor failed");
    assert_eq!(info.read().object, "", "the cursor cannot move past what was not listed");
}

#[tokio::test]
async fn a_bucket_that_is_gone_fails_the_job() {
    let Run { run, store, info, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &["a/"], Vec::new(), "").await;
    *store.walk_missing_bucket.lock().unwrap() = true;

    let error = run.clone().execute().await.expect_err("the bucket of the job is not there");
    assert!(is_err_bucket_not_found(&error), "the run hands back the reason the walk failed: {error}");
    assert!(info.read().failed && !info.read().complete, "a job whose bucket is gone failed");
    assert!(info.read().paused_reason.is_empty(), "a missing bucket is not an outage");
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
    let path = info.read().get_job_report_path().expect("an expire job writes an expire report");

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
    assert!(info.read().refused(), "the reason of the refusal is recorded before the run stops");
    assert!(run.ensure_running().is_err(), "the workers of a refused run stop at once");

    let refused = info.read().refused();
    run.mark_outcome(refused);
    assert!(info.read().failed && !info.read().complete, "a refused run did not finish");
}

#[tokio::test]
async fn an_outage_pauses_the_job_and_saves_it_without_calling_it_a_failure() {
    let Run { run, store, info, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[], vec![version("a.jpg", true, false)], "").await;

    run.refuse(batch_unavailable("IAM is not initialized", Some(anyhow!("the store is not ready"))).expect("an unavailable dependency"));
    assert!(!info.read().refused(), "an outage is not a decision about the job");
    assert_eq!(info.read().paused_reason, "IAM is not initialized: the store is not ready");
    assert!(run.ensure_running().is_err(), "the workers of a run that stopped for an outage stop at once");

    let error = run.settle(WalkEnd::default()).await.expect_err("a run that stopped for an outage hands the outage back");
    assert!(is_batch_job_unavailable(&error), "the outage keeps its kind for whoever starts the job again: {error}");
    assert!(!info.read().failed && !info.read().complete, "a paused job is neither done nor failed");
    let path = info.read().get_job_report_path().expect("an expire job writes an expire report");
    assert!(store.documents.lock().unwrap().contains_key(&path), "the paused state of the job was saved in the meta volume");
}

// --- the versions and keys one run expires: what a delete answers, and what a purge of a whole key leaves counted ---

use crate::internal::auth;
use crate::tests::{TestBatchPolicies, TestIam, state_with_policies};
use crate::{UserIdentity, new_batch_job_submitter_with};

fn account() -> auth::Credentials {
    auth::Credentials { access_key: "worker-key".to_string(), secret_key: "secret".to_string(), parent_user: "worker-key".to_string(), ..Default::default() }
}

// A process state whose IAM knows the account that submitted the job, so a worker can act as that submitter.
fn authorized_app() -> &'static AppState {
    let app = state_with_policies(TestIam::holding("worker-key", UserIdentity { credentials: account(), ..Default::default() }), Arc::new(TestBatchPolicies::default()));
    app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Versioning(versioning::Versioning::default()))));
    app
}

/// A run whose job records who submitted it, with the retry its definition asks for.
async fn authorized_over(rules: Vec<BatchJobExpireFilter>, prefixes: &[&str], listed: Vec<ObjectInfo>, cursor: &str, retry: BatchJobRetry) -> Run {
    let mut expire = definition(rules, prefixes);
    expire.retry = retry;
    let mut job = expire_job(expire);
    let app = authorized_app();
    job.submitter = Some(Arc::new(new_batch_job_submitter_with(&AuthCtx::of(app), &account()).expect("a submitted job records the credential that submitted it")));
    let store = Arc::new(BatchObjects::default());
    *store.listed.lock().unwrap() = listed;
    let info = BatchJobInfoRef::new(BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), object: cursor.to_string(), ..Default::default() });
    let ctx = Ctx::background();
    let run = Arc::new(ExpireRun::new(job.expire.as_ref().expect("an expire job"), ExpireLaunch { ctx: &ctx, api: store.clone(), job: &job, app, info: info.clone() }).await.expect("a run of an expire job"));
    Run { run, store, info }
}

/// A run over one key whose deletes answer `answers` in order; the last answer repeats once they are used up.
async fn run_answering(answers: &[&str]) -> Run {
    let run = authorized_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 1)], &[], vec![version("a.jpg", true, false)], "", retries(3)).await;
    *run.store.delete_answers.lock().unwrap() = answers.iter().map(|answer| answer.to_string()).collect();
    run
}

fn retries(attempts: i64) -> BatchJobRetry {
    BatchJobRetry { attempts, delay: 1_000, ..Default::default() }
}

/// One entry of a batch: the version the walk matched over `photos`, and whether the rule purges the whole key.
fn entry(name: &str, version_id: &str, expire_all: bool) -> ExpireObjInfo {
    ExpireObjInfo { object_info: ObjectInfo { name: name.to_string(), version_id: version_id.to_string(), bucket: "photos".to_string(), mod_time: Timestamp::from_secs_nanos(1_500_000_000, 0), num_versions: 3, ..Default::default() }, expire_all, ..Default::default() }
}

#[tokio::test]
async fn a_version_a_rule_matches_is_deleted_by_its_version_id() {
    let Run { run, store, info } = run_answering(&[]).await;
    let mut counts = BatchCounts::default();

    run.expire_entries(&[entry("a.jpg", "v-1", false)], &mut counts).await.expect("the version is expired");

    assert_eq!(*store.version_deletes.lock().unwrap(), vec![("photos".to_string(), "a.jpg".to_string(), "v-1".to_string(), false)], "the run deletes the version the walk matched, not the key");
    assert_eq!((counts.objects, counts.objects_failed, counts.delete_markers_failed, counts.versions_skipped, counts.keys_refused), (0, 0, 0, 0, 0), "an expired version is neither a failure nor a skip");
    assert_eq!(info.read().objects, 1, "a removed version is counted at once, not at the cursor of the walk");
    assert_eq!(info.read().delete_markers, 0, "a version is not a delete marker");
}

#[tokio::test]
async fn a_version_object_lock_protects_is_left_in_place_and_not_retried() {
    let Run { run, store, info } = run_answering(&["locked"]).await;
    let mut counts = BatchCounts::default();

    run.expire_versions(&entry("a.jpg", "v-1", false), &mut counts).await.expect("a protected version is settled without an error");

    assert_eq!(store.version_deletes.lock().unwrap().len(), 1, "a version Object Lock protects is asked for once");
    assert_eq!(counts.versions_skipped, 1, "a protected version is a skip, not a failure");
    assert_eq!((counts.objects_failed, counts.delete_markers_failed, counts.keys_refused), (0, 0, 0), "a skip is not counted anywhere else");
    assert_eq!((info.read().objects, info.read().objects_failed, info.read().versions_skipped_locked), (0, 0, 0), "the skip is counted at the cursor, so a resumed run does not count it twice");
}

#[tokio::test]
async fn a_version_another_request_removed_is_not_counted_twice() {
    let Run { run, store, info } = run_answering(&["version gone"]).await;
    let mut counts = BatchCounts::default();

    run.expire_versions(&entry("a.jpg", "v-1", false), &mut counts).await.expect("a version that is gone needs no further attempt");

    assert_eq!(store.version_deletes.lock().unwrap().len(), 1, "a version that is gone is not asked for again");
    assert_eq!((counts.objects_failed, counts.versions_skipped, counts.keys_refused), (0, 0, 0), "a version removed concurrently is not a failure");
    assert_eq!((info.read().objects, info.read().delete_markers), (0, 0), "the run did not remove it, so it counts nothing");
}

#[tokio::test]
async fn a_version_of_a_key_that_was_deleted_is_expired_as_well() {
    let Run { run, store, info } = run_answering(&["object gone"]).await;
    let mut counts = BatchCounts::default();

    run.expire_versions(&entry("a.jpg", "v-1", false), &mut counts).await.expect("a key that is gone leaves nothing to expire");

    assert_eq!(store.version_deletes.lock().unwrap().len(), 1, "the run does not try the key again");
    assert_eq!((counts.objects_failed, counts.versions_skipped, counts.keys_refused), (0, 0, 0), "a key that is gone is not a failure");
    assert_eq!((info.read().objects, info.read().objects_failed), (0, 0));
}

#[tokio::test]
async fn a_store_that_refuses_a_delete_is_tried_again_and_the_version_counted_as_failed() {
    let Run { run, store, info } = authorized_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 1)], &[], vec![version("a.jpg", true, false)], "", retries(2)).await;
    *store.delete_answers.lock().unwrap() = vec!["refused".to_string()].into();
    let mut counts = BatchCounts::default();

    run.expire_versions(&entry("a.jpg", "v-1", false), &mut counts).await.expect("a version that cannot be expired is a count, not an error");

    assert_eq!(store.version_deletes.lock().unwrap().len(), 2, "the run tries the delete as many times as the job asks");
    assert_eq!((counts.objects_failed, counts.delete_markers_failed), (1, 0), "the version left in place is one failed object");
    assert_eq!((info.read().objects, info.read().objects_failed), (0, 0), "a failure is counted at the cursor, so a resumed run does not count it twice");
}

#[tokio::test]
async fn a_delete_marker_that_cannot_be_expired_counts_as_a_failed_marker() {
    let Run { run, store, .. } = authorized_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 1)], &[], vec![version("a.jpg", true, false)], "", retries(2)).await;
    *store.delete_answers.lock().unwrap() = vec!["refused".to_string()].into();
    let mut marker = entry("a.jpg", "v-1", false);
    marker.delete_marker = true;
    let mut counts = BatchCounts::default();

    run.expire_versions(&marker, &mut counts).await.expect("a marker that cannot be expired is a count, not an error");

    assert_eq!((counts.objects_failed, counts.delete_markers_failed), (0, 1), "a marker left in place is one failed marker");
    assert_eq!(store.version_deletes.lock().unwrap().len(), 2, "a marker is retried like any other version");
}

#[tokio::test]
async fn an_outage_behind_a_delete_ends_the_job_instead_of_counting_a_failure() {
    let Run { run, store, info } = run_answering(&["outage"]).await;
    let mut counts = BatchCounts::default();

    let error = run.expire_entries(&[entry("a.jpg", "v-1", false)], &mut counts).await.expect_err("an outage stops the run");

    assert!(is_batch_job_stopped(&error), "the run hands the outage back to whoever started the job: {error}");
    assert_eq!(store.version_deletes.lock().unwrap().len(), 1, "an outage is not retried version by version");
    assert_eq!((counts.objects_failed, counts.versions_skipped, counts.keys_refused), (0, 0, 0), "an outage counts nothing: a later run sees the version again");
    assert!(info.read().paused_reason.is_empty(), "the worker that found the outage does not pause the job; its batch does");
}

#[tokio::test]
async fn a_run_that_stopped_expires_no_more_versions() {
    let Run { run, store, .. } = run_answering(&[]).await;
    run.ctx.cancel_with_cause(Some(anyhow!("a drive went down")));
    let mut counts = BatchCounts::default();

    let error = run.expire_versions(&entry("a.jpg", "v-1", false), &mut counts).await.expect_err("a cancelled run stops at once");

    assert_eq!(error.to_string(), "context canceled", "the run says only that its context ended");
    assert!(store.version_deletes.lock().unwrap().is_empty(), "a cancelled run deletes nothing");
    assert_eq!((counts.objects_failed, counts.versions_skipped), (0, 0));
}

#[tokio::test]
async fn a_done_batch_moves_the_cursor_to_its_last_key() {
    let Run { run, store, info } = run_answering(&[]).await;
    let progress = Arc::new(new_batch_progress(run.info.clone(), "photos".to_string()));
    let sequence = progress.begin();
    run.workers.take().await;

    run.clone().expire_batch(vec![entry("a.jpg", "v-1", false), entry("b.jpg", "v-2", false)], progress.clone(), sequence).await;
    progress.finish();

    assert_eq!(store.version_deletes.lock().unwrap().len(), 2, "both versions of the batch were expired");
    assert_eq!(info.read().object, "b.jpg", "the cursor moves to the last key of the batch");
    assert_eq!((info.read().objects, info.read().objects_failed, info.read().versions_skipped_locked), (2, 0, 0), "the versions the batch removed are counted once");
}

#[tokio::test]
async fn a_batch_of_a_run_that_stopped_for_another_reason_is_left_to_a_later_run() {
    let Run { run, store, info } = run_answering(&[]).await;
    run.ctx.cancel_with_cause(Some(anyhow!("a drive went down")));
    let progress = Arc::new(new_batch_progress(run.info.clone(), "photos".to_string()));
    let sequence = progress.begin();
    run.workers.take().await;

    run.clone().expire_batch(vec![entry("a.jpg", "v-1", false)], progress.clone(), sequence).await;
    progress.finish();

    assert!(store.version_deletes.lock().unwrap().is_empty(), "a batch of a run that stopped expires nothing");
    assert_eq!(info.read().object, "", "the cursor does not move past a batch that was not done");
    assert!(!info.read().refused() && !info.read().failed, "a run that stopped for its own reason is not refused by its batch");
    assert!(info.read().paused_reason.is_empty(), "nor is it paused: only an outage pauses a job");
}

#[tokio::test]
async fn the_workers_of_a_run_stop_at_a_cancelled_context() {
    let Run { run, store, info } = run_answering(&[]).await;
    let (batches_tx, batches_rx) = mpsc::channel(4);
    batches_tx.send(vec![entry("a.jpg", "v-1", false)]).await.expect("a batch is handed to the workers");
    run.ctx.cancel_with_cause(Some(anyhow!("a drive went down")));

    run.clone().expire_batches(batches_rx).await;

    assert!(store.version_deletes.lock().unwrap().is_empty(), "a cancelled run does not even start the batch it was handed");
    assert_eq!(info.read().object, "", "the cursor of a run that stopped did not move");
}

#[tokio::test]
async fn a_rule_that_retains_nothing_purges_the_whole_key_once() {
    let Run { run, store, info } = run_answering(&[]).await;
    *store.purge_removed.lock().unwrap() = vec![(5usize, 2usize)].into();
    let mut counts = BatchCounts::default();

    run.expire_all_versions(&entry("a.jpg", "v-1", true), &mut counts).await.expect("the key is purged");

    assert_eq!(*store.version_deletes.lock().unwrap(), vec![("photos".to_string(), "a.jpg".to_string(), String::new(), true)], "the purge names the key, not one version of it");
    assert_eq!((info.read().objects, info.read().delete_markers), (3, 2), "what the purge removed is counted at once, markers apart");
    assert_eq!((counts.keys_refused, counts.objects_failed, counts.delete_markers_failed), (0, 0, 0), "a purge that removed everything is not a failure");
}

#[tokio::test]
async fn a_key_with_a_transitioned_version_is_refused_and_not_retried() {
    let Run { run, store, info } = run_answering(&["transitioned"]).await;
    let mut counts = BatchCounts::default();

    run.expire_all_versions(&entry("a.jpg", "v-1", true), &mut counts).await.expect("a key the purge refuses is settled without an error");

    assert_eq!(store.version_deletes.lock().unwrap().len(), 1, "a key the purge refuses is asked for once");
    assert_eq!(counts.keys_refused, 1, "the refused key is counted as refused");
    assert_eq!((counts.objects_failed, counts.delete_markers_failed, counts.versions_skipped), (0, 0, 0), "a refusal is not a failure and not a skip");
    assert_eq!((info.read().objects, info.read().keys_refused), (0, 0), "the refusal is counted at the cursor of the walk");
}

#[tokio::test]
async fn a_key_whose_latest_version_changed_since_the_walk_is_left_alone() {
    let Run { run, store, .. } = run_answering(&["changed"]).await;
    let mut counts = BatchCounts::default();

    run.expire_all_versions(&entry("a.jpg", "v-1", true), &mut counts).await.expect("a key that changed is not expired");

    assert_eq!(store.version_deletes.lock().unwrap().len(), 1, "the purge is asked for once and finds the key changed");
    assert_eq!((counts.keys_refused, counts.objects_failed, counts.delete_markers_failed, counts.versions_skipped), (0, 0, 0, 0), "a key that changed is neither refused nor failed");
}

#[tokio::test]
async fn a_purge_that_stopped_at_its_budget_continues_without_spending_an_attempt() {
    let Run { run, store, info } = authorized_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[], vec![version("a.jpg", true, false)], "", retries(1)).await;
    *store.delete_answers.lock().unwrap() = vec!["budget".to_string(), String::new()].into();
    *store.purge_removed.lock().unwrap() = vec![(3usize, 0usize), (2usize, 0usize)].into();
    let mut counts = BatchCounts::default();

    run.expire_all_versions(&entry("a.jpg", "v-1", true), &mut counts).await.expect("the next purge removes the rest of the key");

    assert_eq!(store.version_deletes.lock().unwrap().len(), 2, "the purge went on after its budget without spending a retry attempt");
    assert_eq!((info.read().objects, info.read().delete_markers), (5, 0), "both purges counted what they removed");
    assert_eq!((counts.objects_failed, counts.keys_refused), (0, 0), "a key purged over two attempts is not a failure");
}

#[tokio::test]
async fn a_purge_that_keeps_failing_counts_the_versions_it_left_in_place() {
    let Run { run, store, info } = authorized_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[], vec![version("a.jpg", true, false)], "", retries(2)).await;
    *store.delete_answers.lock().unwrap() = vec!["refused".to_string()].into();
    *store.purge_removed.lock().unwrap() = vec![(1usize, 0usize)].into();
    let mut counts = BatchCounts::default();

    run.expire_all_versions(&entry("a.jpg", "v-1", true), &mut counts).await.expect("a purge that cannot finish counts what it left");

    assert_eq!(store.version_deletes.lock().unwrap().len(), 2, "the purge is tried as many times as the job asks");
    assert_eq!(info.read().objects, 2, "each attempt counted the version it removed");
    assert_eq!((counts.objects_failed, counts.delete_markers_failed), (1, 0), "the version the walk saw and no purge removed is one failed object");
}

#[tokio::test]
async fn an_outage_behind_a_purge_ends_the_job_with_what_it_removed_counted() {
    let Run { run, store, info } = run_answering(&["outage"]).await;
    *store.purge_removed.lock().unwrap() = vec![(2usize, 1usize)].into();
    let mut counts = BatchCounts::default();

    let error = run.expire_all_versions(&entry("a.jpg", "v-1", true), &mut counts).await.expect_err("an outage stops the run");

    assert!(is_batch_job_stopped(&error), "the outage keeps its kind for whoever starts the job again: {error}");
    assert_eq!(store.version_deletes.lock().unwrap().len(), 1, "an outage is not retried key by key");
    assert_eq!((info.read().objects, info.read().delete_markers), (1, 1), "what the purge removed before the outage is still counted");
    assert_eq!((counts.objects_failed, counts.keys_refused), (0, 0), "the versions it left are left to a later run");
}

#[tokio::test]
async fn a_failed_purge_of_a_run_that_stopped_is_not_tried_again() {
    let Run { run, store, .. } = run_answering(&["refused"]).await;
    run.ctx.cancel_with_cause(Some(anyhow!("a drive went down")));
    let mut purged = PurgedCounts::default();
    let mut counts = BatchCounts::default();

    let error = run.try_purge(&entry("a.jpg", "v-1", true), 1, &mut purged, &mut counts).await.err().expect("a run that stopped spends no further attempt on a failed purge");

    assert_eq!(error.to_string(), "context canceled", "the run stops at its context, it does not retry: {error}");
    assert_eq!(store.version_deletes.lock().unwrap().len(), 1, "the purge that failed was the only one");
    assert_eq!((counts.keys_refused, counts.objects_failed), (0, 0), "the attempt that was not spent counts nothing");
}

#[tokio::test]
async fn a_batch_that_will_not_fit_is_not_handed_over_and_the_batcher_stops_reading() {
    // EXPIRE_BATCH_SIZE is 10: the eleventh pending version is sent only when the next key ends.
    let Run { run, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 1)], &[], Vec::new(), "").await;
    let listed = std::iter::once(version("a.jpg", true, false))
        .chain((0..=EXPIRE_BATCH_SIZE as u32).map(|_| version("a.jpg", false, false)))
        .chain(std::iter::once(version("b.jpg", true, false)))
        .collect::<Vec<_>>();

    let (results_tx, results_rx) = mpsc::channel(1);
    let (batches_tx, mut batches_rx) = mpsc::channel(1);
    batches_tx.try_send(Vec::new()).expect("the channel of the batches has one free slot to fill");

    let drive = async {
        for item in listed {
            results_tx.send(ItemOrErr { item, err: None }).await.expect("the batcher reads the listing");
        }
        // The batcher holds the last item once the one slot of the listing channel is free again, and it is holding its batch by then.
        while results_tx.capacity() == 0 {
            tokio::task::yield_now().await;
        }
        run.ctx.cancel();
    };
    let batched = async { ExpireBatcher::new(&run, batches_tx).collect(results_rx, &run.ctx.child()).await };
    let ((), walk_end) = tokio::join!(drive, batched);

    assert!(!walk_end.failed && walk_end.listing_error.is_none(), "the listing itself never failed: the run stopped while the batcher held a batch");
    let sentinel = batches_rx.recv().await.expect("the batch the test put into the one slot of the channel");
    assert!(sentinel.is_empty(), "the workers were handed nothing but what the test put in the channel first");
    assert!(batches_rx.try_recv().is_err(), "a batch the stopped run cannot take is not forced on a worker");
    assert!(!run.walk_done.load(Ordering::SeqCst), "a walk that stopped with its run does not report that it reached its end");
}

// --- how a run stops: the context it was started in, its saver, and a save that is too slow ---

#[tokio::test]
async fn a_run_whose_server_context_went_away_stops_without_a_walk() {
    let server = Ctx::background();
    let Run { run, store, info } = run_under(&server, vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &["a/", "b/"], vec![version("a/x.jpg", true, false)], "").await;

    server.cancel();
    let error = run.clone().execute().await.expect_err("a run cut short by the shutdown of its server hands the reason back");

    assert_eq!(error.to_string(), "context canceled", "the run hands back the end of its context: {error}");
    assert!(store.walks.lock().unwrap().is_empty(), "the walk of a run whose server went away never starts");
    assert!(!info.read().failed && !info.read().complete, "a run cut short by the shutdown of its server neither finished nor failed: a later run resumes it from the cursor");
    assert!(info.read().paused_reason.is_empty(), "a shutdown is neither an outage nor a missing bucket: the job is not put back in the queue");
    let path = info.read().get_job_report_path().expect("an expire job writes an expire report");
    assert!(store.documents.lock().unwrap().contains_key(&path), "the state of a run cut short was still saved");
}

#[tokio::test]
async fn a_listing_that_fails_after_the_run_stopped_adds_no_second_cause() {
    let Run { run, store, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &["a/"], Vec::new(), "").await;
    *store.walk_error.lock().unwrap() = true;
    let walk_ctx = run.ctx.child();
    walk_ctx.cancel_with_cause(Some(anyhow!("the run was stopped")));
    let (results_tx, _results_rx) = mpsc::channel(1);

    assert!(!run.walk_prefix(&walk_ctx, "a/", &results_tx).await, "the walk still says the listing failed");

    assert!(run.ctx.cause_err().is_none(), "the run keeps the cause it already had: it is not rewritten by a later failure");
}

#[tokio::test(start_paused = true)]
async fn the_saver_of_a_running_run_writes_when_its_timer_fires() {
    let Run { run, store, info } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[], Vec::new(), "").await;
    let path = info.read().get_job_report_path().expect("an expire job writes an expire report");
    let quit = CancellationToken::new();

    let saver = tokio::spawn(run.clone().save_periodically(quit.clone()));
    tokio::time::sleep(Duration::from_secs(11)).await;

    assert_eq!(store.write_paths.lock().unwrap().iter().filter(|written| *written == &path).count(), 1, "the timer of the saver wrote the state of the job once in ten seconds");

    quit.cancel();
    saver.await.expect("the saver ends with the run");
    assert_eq!(store.write_paths.lock().unwrap().iter().filter(|written| *written == &path).count(), 2, "the saver wrote the state once more as it stopped");
}

#[tokio::test]
async fn a_state_save_that_overruns_its_limit_is_dropped() {
    let job = expire_job(definition(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[]));
    let store = Arc::new(BatchObjects::default());
    *store.save_delay.lock().unwrap() = Duration::from_millis(200);
    let info = BatchJobInfoRef::new(BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), ..Default::default() });
    let ctx = Ctx::background();
    let mut run = ExpireRun::new(job.expire.as_ref().expect("an expire job"), ExpireLaunch { ctx: &ctx, api: store.clone(), job: &job, app: app(), info: info.clone() }).await.expect("a run of an expire job");
    run.persist_limit = Duration::from_millis(20);
    let path = info.read().get_job_report_path().expect("an expire job writes an expire report");

    run.persist(Duration::ZERO).await;

    assert!(!store.documents.lock().unwrap().contains_key(&path), "a state that does not fit its limit is not written behind the run");
    assert!(!run.ctx.is_cancelled(), "a save that was cut off does not end the run");
}

/// A run whose job reports to `endpoint`; its walk lists nothing.
async fn run_reporting_to(endpoint: &str) -> Run {
    let mut expire = definition(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[]);
    expire.notification_cfg = BatchJobNotification { endpoint: endpoint.to_string(), ..Default::default() };
    let job = expire_job(expire);
    let store = Arc::new(BatchObjects::default());
    let info = BatchJobInfoRef::new(BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), ..Default::default() });
    let ctx = Ctx::background();
    let run = Arc::new(ExpireRun::new(job.expire.as_ref().expect("an expire job"), ExpireLaunch { ctx: &ctx, api: store.clone(), job: &job, app: app(), info: info.clone() }).await.expect("a run of an expire job"));
    Run { run, store, info }
}

#[tokio::test]
async fn a_run_that_cannot_reach_its_notification_endpoint_still_ends() {
    let Run { run, store, info } = run_reporting_to("https://hooks.example.com/expire").await;
    let path = info.read().get_job_report_path().expect("an expire job writes an expire report");

    run.clone().settle(WalkEnd::default()).await.expect("a job that finished ends even when its endpoint cannot be reached");

    assert!(info.read().complete && !info.read().failed, "the walk reached its end, so the job is done");
    assert!(store.documents.lock().unwrap().contains_key(&path), "the state of the finished job was saved before the report was attempted");
}

#[tokio::test]
async fn a_worker_that_does_not_know_who_submitted_the_job_deletes_nothing() {
    let Run { run, store, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 1)], &[], vec![version("a.jpg", true, false)], "").await;
    let mut counts = BatchCounts::default();

    let error = run.expire_entries(&[entry("a.jpg", "v-1", false)], &mut counts).await.expect_err("a run cannot delete as a submitter it does not know");

    assert!(is_batch_job_stopped(&error), "an unknown submitter stops the job: {error}");
    assert!(store.version_deletes.lock().unwrap().is_empty(), "no version was deleted");
    assert_eq!((counts.objects, counts.objects_failed), (0, 0), "a version that was never attempted is counted nowhere");
    assert!(!is_batch_job_unavailable(&error), "a submitter the run cannot resolve is a denial, not an outage: its worker refuses the job instead of pausing it");
}

#[tokio::test]
async fn a_purge_of_a_run_that_stopped_is_not_started() {
    let Run { run, store, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[], vec![version("a.jpg", true, false)], "").await;
    let mut counts = BatchCounts::default();
    run.ctx.cancel_with_cause(Some(anyhow!("the server is shutting down")));

    let error = run.expire_all_versions(&entry("a.jpg", "v-1", true), &mut counts).await.expect_err("a stopped run does not start purging a key");

    assert_eq!(error.to_string(), "context canceled", "a stopped run ends the attempt at once, before any purge: {error}");
    assert!(store.deleted.lock().unwrap().is_empty(), "nothing was purged");
    assert_eq!(counts.keys_refused, 0, "a run that stopped refused no key");
}

// The worker count of a run is read from the server environment once per process, so a broken value is exercised in a child.
const WORKERS_CHILD: &str = "S3LITE_BATCH_EXPIRE_WORKERS_UNIT_CHILD";
const WORKERS_TEST: &str = "batch_expire::expire_run::expire_run_tests::a_run_of_a_server_configured_with_a_broken_worker_count_does_not_start";

#[tokio::test]
async fn a_run_of_a_server_configured_with_a_broken_worker_count_does_not_start() {
    if std::env::var_os(WORKERS_CHILD).is_some() {
        let Run { .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[], Vec::new(), "").await;
        return;
    }

    let output = std::process::Command::new(std::env::current_exe().expect("the test binary itself"))
        .args(["--exact", WORKERS_TEST, "--nocapture"])
        .env(WORKERS_CHILD, "1")
        .env("_S3LITE_BATCH_EXPIRATION_WORKERS", "many")
        .output()
        .expect("the child could not be run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success(), "a run cannot be built with \"many\" workers: {stdout}");
    assert!(stderr.contains("invalid digit found in string"), "the server says the worker count it was given is not a number: {stderr}");
}
