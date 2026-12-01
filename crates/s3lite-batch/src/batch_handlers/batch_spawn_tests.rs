//! What a node builds when it starts its batch job pool, and what the two versioning questions of a
//! replication job answer when a bucket is missing, unreadable, or simply does not keep versions.
#![warn(unused_must_use)]

use super::*;
use crate::batch_handlers::constants::{BATCH_JOB_PREFIX, BATCH_JOB_REPORTS_PREFIX};
use crate::batch_objects_tests::BatchObjects;
use crate::batch_retry::BatchJobOwner;
use crate::s3_client::pkg::credentials;
use crate::tests::{Remote, Reply};
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering;
use std::time::Instant;

// --- the bucket of this cluster ---

#[tokio::test]
async fn the_bucket_of_this_cluster_answers_whether_it_keeps_versions() {
    let store = BatchObjects::default();
    store.buckets.lock().unwrap().insert("photos".to_string());

    *store.local_versioning.lock().unwrap() = true;
    assert!(local_bucket_versioning(&Ctx::background(), &store, "photos").await.unwrap(), "a bucket that keeps versions is reported as keeping them");

    *store.local_versioning.lock().unwrap() = false;
    assert!(!local_bucket_versioning(&Ctx::background(), &store, "photos").await.unwrap(), "a bucket that does not is reported as it is");
}

#[tokio::test]
async fn a_source_bucket_that_is_not_here_is_answered_as_a_missing_source() {
    let store = BatchObjects::default();

    let error = local_bucket_versioning(&Ctx::background(), &store, "photos").await.err().expect("this cluster has no photos bucket");
    let problem = error.downcast_ref::<BatchReplicationJobError>().expect("a batch job error naming the code the submitter sees");
    assert_eq!(problem.code, "NoSuchSourceBucket", "the job says which end is missing a bucket: {problem:?}");
    assert_eq!(problem.http_status_code, 404);
    assert_eq!(problem.description, "The specified bucket photos does not exist");
}

#[tokio::test]
async fn a_source_bucket_that_cannot_be_read_is_the_answer_of_the_store_and_not_a_missing_bucket() {
    let store = BatchObjects::default();
    *store.bucket_error.lock().unwrap() = true;

    let error = local_bucket_versioning(&Ctx::background(), &store, "photos").await.err().expect("the bucket index of the store is unreadable");
    assert!(error.downcast_ref::<BatchReplicationJobError>().is_none(), "an unreadable store is not a job refusal about a bucket");
    assert_eq!(error.to_string(), "the bucket index is not readable", "the failure of the store is passed through as it is");
}

// --- the bucket at the far end ---

// A client for the far end of a job over the in-process transport: no listener and no port is involved.
fn far_end(answers: &[(&str, Reply)]) -> (Arc<Remote>, s3c::Core) {
    let far = Remote::new();
    for (part, reply) in answers {
        far.answer("GET", part, reply.clone());
    }
    let transport: Option<Arc<dyn s3c::RoundTripper>> = Some(far.clone());
    let core = s3c::new_core(
        "target.example.com",
        &s3c::Options {
            creds: credentials::new_static_v4("AKTARGET", "secret-of-the-far-end", ""),
            secure: true,
            transport,
            bucket_lookup: s3c::BUCKET_LOOKUP_PATH,
            max_retries: s3c::NO_RETRIES,
            ..Default::default()
        },
    )
    .expect("a client for the far end of the job");
    (far, core)
}

#[tokio::test]
async fn a_target_bucket_the_far_end_refuses_for_another_reason_keeps_that_answer() {
    let (_far, core) = far_end(&[
        ("location", Reply::xml("<LocationConstraint>eu-west-1</LocationConstraint>")),
        ("versioning", Reply::error(http::StatusCode::FORBIDDEN, "AccessDenied", "the far end does not let this credential look")),
    ]);

    let error = remote_bucket_versioning(&Ctx::background(), &core, "archive").await.err().expect("the far end refused the question");
    let response = s3c::to_error_response(&error);
    assert_eq!(response.code, "AccessDenied", "only a bucket the far end says is missing becomes NoSuchTargetBucket: {response:?}");
}

#[tokio::test]
async fn a_target_bucket_the_far_end_says_is_missing_becomes_a_missing_target() {
    let (_far, core) = far_end(&[
        ("location", Reply::xml("<LocationConstraint>eu-west-1</LocationConstraint>")),
        ("versioning", Reply::error(http::StatusCode::NOT_FOUND, "NoSuchBucket", "the bucket is not there")),
    ]);

    let error = remote_bucket_versioning(&Ctx::background(), &core, "archive").await.err().expect("the far end has no such bucket");
    let problem = error.downcast_ref::<BatchReplicationJobError>().expect("a batch job error naming the code the submitter sees");
    assert_eq!(problem.code, "NoSuchTargetBucket");
    assert_eq!(problem.http_status_code, 404);
}

// --- the pool a node builds for its jobs ---

/// A pool built the way the node builds it, with the object layer of the test behind it.
fn built_pool(workers: i64, store: Arc<BatchObjects>) -> (Arc<BatchJobPool>, Ctx) {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let ctx = Ctx::background();
    let pool = new_batch_job_pool(ctx.clone(), store, workers, app);
    (pool, ctx)
}

#[tokio::test]
async fn a_new_pool_holds_the_workers_it_was_asked_for_and_starts_their_queue() {
    let store = Arc::new(BatchObjects::default());
    let (pool, ctx) = built_pool(3, store.clone());

    assert_eq!(pool.worker_size.load(Ordering::SeqCst), 3, "three job workers were asked for and three were counted");
    assert!(pool.jmu.lock().job_owners.is_empty(), "a pool that has not looked at the meta volume yet owns no job");
    ctx.cancel();
    tokio::time::sleep(Duration::from_millis(250)).await;
}

#[tokio::test]
async fn the_retry_loop_of_a_new_pool_hands_a_paused_job_back_to_the_queue() {
    let store = Arc::new(BatchObjects::default());
    let (pool, ctx) = built_pool(0, store.clone());
    assert_eq!(pool.worker_size.load(Ordering::SeqCst), 0, "a pool of no workers starts none: the queue stays for the test to read");

    let job = Arc::new(BatchJobRequest { id: "job-1".to_string(), ..Default::default() });
    pool.jmu.lock().job_owners.insert(job.id.clone(), BatchJobOwner { req: Some(job.clone()), state: "paused".to_string(), due: Some(Instant::now()), ..Default::default() });

    let requeued = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if pool.jmu.lock().job_owners["job-1"].state == "queued" {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or(false);
    assert!(requeued, "the retry loop of the pool woke up and moved the job whose time came back to the queue");

    let taken = pool.job_ch_rx.lock().await.recv().await.expect("the re-queued request is in the queue of the pool");
    assert!(Arc::ptr_eq(&taken, &job), "the queue holds the very request that was paused, not a copy of it");
    ctx.cancel();
    tokio::time::sleep(Duration::from_millis(250)).await;
}

#[tokio::test]
async fn the_resume_and_cleanup_loop_scans_the_manifests_once_and_then_keeps_cleaning() {
    let store = Arc::new(BatchObjects::default());
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let ctx = Ctx::background();
    let pool = Arc::new(BatchJobPool {
        ctx: ctx.clone(),
        obj_layer: store.clone(),
        mu: parking_lot::Mutex::new(()),
        job_ch: tokio::sync::mpsc::channel(4).0,
        job_ch_rx: Arc::new(tokio::sync::Mutex::new(tokio::sync::mpsc::channel(4).1)),
        jmu: parking_lot::Mutex::new(BatchJobPoolState::default()),
        worker_kill_ch: tokio::sync::mpsc::channel(1).0,
        worker_kill_rx: Arc::new(tokio::sync::Mutex::new(tokio::sync::mpsc::channel(1).1)),
        worker_size: std::sync::atomic::AtomicI64::new(0),
        app,
        host: app.host_ports(),
    });

    let wait: BatchRandomWait = Arc::new(|| Duration::from_millis(1));
    spawn_resume_and_cleanup(&pool, wait);

    let scanned = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if pool.jmu.lock().discovery_done {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or(false);
    assert!(scanned, "the startup discovery ran once and reported itself finished");

    let cleaned = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let walks = store.walks.lock().unwrap().clone();
            if walks.iter().any(|(_bucket, prefix)| prefix == BATCH_JOB_REPORTS_PREFIX) {
                return walks;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the report cleanup of the pool woke up and walked the reports prefix");
    assert!(cleaned.iter().any(|(_bucket, prefix)| prefix == BATCH_JOB_PREFIX), "the discovery walked the manifests of the jobs first: {cleaned:?}");

    ctx.cancel();
    tokio::time::sleep(Duration::from_millis(250)).await;
    let walks = store.walks.lock().unwrap().clone();
    assert_eq!(walks.iter().filter(|(_bucket, prefix)| prefix == BATCH_JOB_PREFIX).count(), 1, "the startup discovery scans the manifests once, not on every turn of the cleanup loop: {walks:?}");
}
#[tokio::test]
async fn a_discovery_that_panics_is_not_run_again_when_the_supervisor_restarts_the_loop() {
    let store = Arc::new(BatchObjects::default());
    *store.walk_panics.lock().unwrap() = BATCH_JOB_PREFIX.to_string();
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let ctx = Ctx::background();
    let pool = Arc::new(BatchJobPool {
        ctx: ctx.clone(),
        obj_layer: store.clone(),
        mu: parking_lot::Mutex::new(()),
        job_ch: tokio::sync::mpsc::channel(4).0,
        job_ch_rx: Arc::new(tokio::sync::Mutex::new(tokio::sync::mpsc::channel(4).1)),
        jmu: parking_lot::Mutex::new(BatchJobPoolState::default()),
        worker_kill_ch: tokio::sync::mpsc::channel(1).0,
        worker_kill_rx: Arc::new(tokio::sync::Mutex::new(tokio::sync::mpsc::channel(1).1)),
        worker_size: std::sync::atomic::AtomicI64::new(0),
        app,
        host: app.host_ports(),
    });

    let wait: BatchRandomWait = Arc::new(|| Duration::from_millis(1));
    spawn_resume_and_cleanup(&pool, wait);

    let walks = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let seen = store.walks.lock().unwrap().clone();
            if seen.iter().any(|(_bucket, prefix)| prefix == BATCH_JOB_REPORTS_PREFIX) {
                return seen;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the report cleanup kept running after the discovery of the same loop panicked: the supervisor restarted it");
    assert_eq!(walks.iter().filter(|(_bucket, prefix)| prefix == BATCH_JOB_PREFIX).count(), 1, "the restarted loop did not scan the manifests a second time: {walks:?}");
    assert!(!pool.jmu.lock().discovery_done, "the discovery that panicked never reported itself finished, and the restart does not run it again: {walks:?}");

    ctx.cancel();
    tokio::time::sleep(Duration::from_millis(250)).await;
}
