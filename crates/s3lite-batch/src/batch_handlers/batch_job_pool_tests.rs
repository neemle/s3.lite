//! What the pool does on its own: the reports it cleans, the jobs it discovers, and how a worker runs one.
#![warn(unused_must_use)]
use super::*;
use crate::batch_objects_tests::BatchObjects;
use crate::{
    BATCH_EXPIRE_FORMAT, BATCH_EXPIRE_NAME, BATCH_EXPIRE_VERSION_V1, BATCH_KEY_ROTATE_VERSION_V1,
    BATCH_KEY_ROTATION_FORMAT, BATCH_KEY_ROTATION_NAME, BatchJobExpire, BatchJobKeyRotateV1,
    BatchJobReplicateV1, admin_types,
};
use crate::batch_handlers::constants::{BATCH_REPL_FORMAT, BATCH_REPL_NAME, BATCH_REPL_VERSION_V1};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_types::cmd::{Endpoint, ProxyEndpoint};
use s3lite_time::Timestamp;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

/// A pool built the way the server builds one, over a store the test fills.
fn pool(channel: usize) -> (Arc<BatchJobPool>, Arc<BatchObjects>) {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let store = Arc::new(BatchObjects::default());
    let (job_ch, job_ch_rx) = tokio::sync::mpsc::channel::<Arc<BatchJobRequest>>(channel);
    let (worker_kill_ch, worker_kill_rx) = tokio::sync::mpsc::channel::<()>(4);
    let pool = Arc::new(BatchJobPool {
        ctx: Ctx::background(),
        obj_layer: store.clone(),
        mu: parking_lot::Mutex::new(()),
        job_ch,
        job_ch_rx: Arc::new(tokio::sync::Mutex::new(job_ch_rx)),
        jmu: parking_lot::Mutex::new(BatchJobPoolState::default()),
        worker_kill_ch,
        worker_kill_rx: Arc::new(tokio::sync::Mutex::new(worker_kill_rx)),
        worker_size: std::sync::atomic::AtomicI64::new(0),
        app,
        host: app.host_ports(),
    });
    (pool, store)
}

fn expire_report(id: &str) -> String {
    path_join(&[BATCH_JOB_REPORTS_PREFIX, id, BATCH_EXPIRE_NAME])
}

fn rotate_report(id: &str) -> String {
    path_join(&[BATCH_JOB_REPORTS_PREFIX, id, BATCH_KEY_ROTATION_NAME])
}

fn replicate_report(id: &str) -> String {
    path_join(&[BATCH_JOB_REPORTS_PREFIX, id, BATCH_REPL_NAME])
}

fn manifest(id: &str) -> String {
    path_join(&[BATCH_JOB_PREFIX, id])
}

/// The bytes of a finished expire report as the store keeps them: the header of its kind, then the record.
fn expire_report_bytes(job_id: &str, last_update: Timestamp) -> Vec<u8> {
    let record = BatchJobInfo {
        job_id: job_id.to_string(),
        job_type: admin_types::BATCH_JOB_EXPIRE.to_string(),
        version: BATCH_EXPIRE_VERSION_V1 as i64,
        complete: true,
        last_update,
        ..Default::default()
    };
    let mut data = BATCH_EXPIRE_FORMAT.to_le_bytes().to_vec();
    data.extend_from_slice(&BATCH_EXPIRE_VERSION_V1.to_le_bytes());
    data.extend_from_slice(&record.encode_msg(Vec::new()));
    data
}

/// The bytes of a finished report of another kind, so that a worker can be shown a job that has nothing left to run.
fn finished_report_bytes(path: &str, job_id: &str) -> Vec<u8> {
    let (format, version) = if path.ends_with(BATCH_REPL_NAME) {
        (BATCH_REPL_FORMAT, BATCH_REPL_VERSION_V1)
    } else {
        (BATCH_KEY_ROTATION_FORMAT as u16, BATCH_KEY_ROTATE_VERSION_V1)
    };
    let record = BatchJobInfo {
        job_id: job_id.to_string(),
        job_type: admin_types::BATCH_JOB_EXPIRE.to_string(),
        version: BATCH_REPL_VERSION_V1 as i64,
        complete: true,
        last_update: Timestamp::from_secs_nanos(1_000_000_000, 0),
        ..Default::default()
    };
    let mut data = format.to_le_bytes().to_vec();
    data.extend_from_slice(&version.to_le_bytes());
    data.extend_from_slice(&record.encode_msg(Vec::new()));
    data
}

fn manifest_bytes(id: &str) -> Vec<u8> {
    BatchJobRequest { id: id.to_string(), ..Default::default() }.encode_msg(Vec::new())
}

fn list(store: &BatchObjects, names: &[&str]) {
    let mut listed = store.listed.lock().unwrap();
    for name in names {
        listed.push(ObjectInfo { name: (*name).to_string(), ..Default::default() });
    }
}

fn write(store: &BatchObjects, path: &str, bytes: &[u8]) {
    store.documents.lock().unwrap().insert(path.to_string(), bytes.to_vec());
}

fn removed_objects(store: &BatchObjects) -> Vec<String> {
    store.deleted.lock().unwrap().iter().map(|(_bucket, object)| object.clone()).collect()
}

fn queued(pool: &BatchJobPool) -> Vec<String> {
    let mut channel = pool.job_ch_rx.try_lock().expect("no worker holds the channel in these tests");
    let mut ids = Vec::new();
    while let Ok(request) = channel.try_recv() {
        ids.push(request.id.clone());
    }
    ids
}

fn walked_prefixes(store: &BatchObjects) -> Vec<String> {
    store.walks.lock().unwrap().iter().map(|(_bucket, prefix)| prefix.clone()).collect()
}

// --- the reports of finished jobs ---

#[tokio::test]
async fn the_report_of_a_job_that_finished_long_ago_is_removed_with_the_job() {
    let (pool, store) = pool(4);
    let report = expire_report("job-1");
    write(&store, &report, &expire_report_bytes("job-1", Timestamp::from_secs_nanos(1_000_000_000, 0)));
    write(&store, &manifest("job-1"), &manifest_bytes("job-1"));
    list(&store, &[&report]);

    pool.cleanup_reports_once().await;

    assert_eq!(removed_objects(&store), vec![manifest("job-1").as_str(), report.as_str()].to_vec(), "the job goes before its report, so a finished job is never resumed without its outcome");
    let documents = store.documents.lock().unwrap();
    assert!(!documents.contains_key(&manifest("job-1")) && !documents.contains_key(&report), "both are gone from the store");
    assert_eq!(walked_prefixes(&store), vec![BATCH_JOB_REPORTS_PREFIX.to_string()], "the cleanup walks the reports, never the manifests");
}

#[tokio::test]
async fn a_failed_job_older_than_the_keep_is_removed_as_well() {
    let (pool, store) = pool(4);
    let report = expire_report("job-1");
    let record = BatchJobInfo {
        job_id: "job-1".to_string(),
        job_type: admin_types::BATCH_JOB_EXPIRE.to_string(),
        version: BATCH_EXPIRE_VERSION_V1 as i64,
        failed: true,
        last_update: Timestamp::from_secs_nanos(1_000_000_000, 0),
        ..Default::default()
    };
    let mut data = BATCH_EXPIRE_FORMAT.to_le_bytes().to_vec();
    data.extend_from_slice(&BATCH_EXPIRE_VERSION_V1.to_le_bytes());
    data.extend_from_slice(&record.encode_msg(Vec::new()));
    write(&store, &report, &data);
    list(&store, &[&report]);

    pool.cleanup_reports_once().await;

    assert_eq!(removed_objects(&store), vec![manifest("job-1").as_str(), report.as_str()].to_vec(), "a job that failed is as finished as one that completed, and its manifest is still removed first");
}

#[tokio::test]
async fn a_report_that_is_still_recent_is_left_alone() {
    let (pool, store) = pool(4);
    let report = expire_report("job-1");
    write(&store, &report, &expire_report_bytes("job-1", Timestamp::now()));
    list(&store, &[&report]);

    pool.cleanup_reports_once().await;

    assert!(removed_objects(&store).is_empty(), "the keep of three days has not passed");
    assert!(store.documents.lock().unwrap().contains_key(&report), "the report is still there to be described");
}

#[tokio::test]
async fn a_report_of_a_job_that_has_not_ended_is_never_removed() {
    let (pool, store) = pool(4);
    let report = expire_report("job-1");
    let record = BatchJobInfo {
        job_id: "job-1".to_string(),
        job_type: admin_types::BATCH_JOB_EXPIRE.to_string(),
        version: BATCH_EXPIRE_VERSION_V1 as i64,
        last_update: Timestamp::from_secs_nanos(1_000_000_000, 0),
        ..Default::default()
    };
    let mut data = BATCH_EXPIRE_FORMAT.to_le_bytes().to_vec();
    data.extend_from_slice(&BATCH_EXPIRE_VERSION_V1.to_le_bytes());
    data.extend_from_slice(&record.encode_msg(Vec::new()));
    write(&store, &report, &data);
    write(&store, &manifest("job-1"), &manifest_bytes("job-1"));
    list(&store, &[&report]);

    pool.cleanup_reports_once().await;

    assert!(removed_objects(&store).is_empty(), "a job that can still be resumed keeps both of its records");
}

#[tokio::test]
async fn a_report_that_names_no_job_is_removed_on_its_own() {
    let (pool, store) = pool(4);
    let report = expire_report("job-1");
    let record = BatchJobInfo {
        job_type: admin_types::BATCH_JOB_EXPIRE.to_string(),
        version: BATCH_EXPIRE_VERSION_V1 as i64,
        complete: true,
        last_update: Timestamp::from_secs_nanos(1_000_000_000, 0),
        ..Default::default()
    };
    let mut data = BATCH_EXPIRE_FORMAT.to_le_bytes().to_vec();
    data.extend_from_slice(&BATCH_EXPIRE_VERSION_V1.to_le_bytes());
    data.extend_from_slice(&record.encode_msg(Vec::new()));
    write(&store, &report, &data);
    list(&store, &[&report]);

    pool.cleanup_reports_once().await;

    assert_eq!(removed_objects(&store), vec![report.clone()], "there was no manifest to remove first, so only the report goes");
}

#[tokio::test]
async fn a_report_that_cannot_be_read_leaves_the_store_alone() {
    let (pool, store) = pool(4);
    let missing = expire_report("job-1");
    let unreadable = expire_report("job-2");
    store.bad_reads.lock().unwrap().insert(unreadable.clone());
    list(&store, &[&missing, &unreadable]);

    pool.cleanup_reports_once().await;

    assert!(removed_objects(&store).is_empty(), "a report the pool cannot read is not a finished job it may delete");
}

#[tokio::test]
async fn a_finished_job_whose_manifest_cannot_be_removed_keeps_its_report() {
    let (pool, store) = pool(4);
    let report = expire_report("job-1");
    write(&store, &report, &expire_report_bytes("job-1", Timestamp::from_secs_nanos(1_000_000_000, 0)));
    write(&store, &manifest("job-1"), &manifest_bytes("job-1"));
    *store.delete_error.lock().unwrap() = true;
    list(&store, &[&report]);

    pool.cleanup_reports_once().await;

    assert!(store.documents.lock().unwrap().contains_key(&report), "the report outlives the job it belongs to, so a resumed job still sees its outcome");
    assert_eq!(removed_objects(&store), vec![manifest("job-1")], "the pool tried the job first and stopped there");
}

#[tokio::test]
async fn a_report_walk_that_fails_cleans_nothing_and_a_broken_key_does_not_stop_the_rest() {
    let (broken, store) = pool(4);
    *store.walk_error.lock().unwrap() = true;
    broken.cleanup_reports_once().await;
    assert_eq!(walked_prefixes(&store), vec![BATCH_JOB_REPORTS_PREFIX.to_string()], "the walk was still asked for the reports");
    assert!(removed_objects(&store).is_empty(), "nothing could be read, so nothing was removed");

    let (pool, store) = pool(4);
    let report = expire_report("job-1");
    write(&store, &report, &expire_report_bytes("job-1", Timestamp::from_secs_nanos(1_000_000_000, 0)));
    list(&store, &[&report]);
    *store.walk_item_error.lock().unwrap() = true;

    pool.cleanup_reports_once().await;

    assert_eq!(removed_objects(&store), vec![manifest("job-1").as_str(), report.as_str()].to_vec(), "the broken key was skipped and the readable report was still cleaned");
}

#[tokio::test]
async fn the_cleanup_waits_between_rounds_and_ends_with_the_pool() {
    let (pool, store) = pool(4);
    let waits = Arc::new(AtomicU32::new(0));
    let counted = waits.clone();
    let cleaning = {
        let pool = pool.clone();
        tokio::spawn(async move {
            pool.cleanup_reports(&move || {
                counted.fetch_add(1, Ordering::SeqCst);
                Duration::from_millis(5)
            })
            .await;
        })
    };
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(waits.load(Ordering::SeqCst) >= 2, "the cleanup drew a new wait after every round: {}", waits.load(Ordering::SeqCst));

    pool.ctx.cancel();
    cleaning.await.expect("the cleanup ends when the pool goes away");
    assert!(walked_prefixes(&store).iter().all(|prefix| prefix == BATCH_JOB_REPORTS_PREFIX), "every round walked the reports of finished jobs");
}
// --- what the startup discovery admits ---

#[tokio::test]
async fn a_pool_with_nothing_stored_finishes_its_discovery_at_once() {
    let (pool, store) = pool(4);

    pool.resume(&|| Duration::ZERO).await;

    assert_eq!(walked_prefixes(&store), vec![BATCH_JOB_PREFIX.to_string()], "the discovery walks the stored manifests once");
    let state = pool.jmu.lock();
    assert!(state.discovery_done, "with nothing stored there is no manifest left to admit");
    assert!(state.job_owners.is_empty(), "and it owns no job");
}

#[tokio::test]
async fn a_pool_that_is_going_away_finishes_its_discovery_without_a_walk() {
    let (pool, store) = pool(4);
    pool.ctx.cancel();

    pool.resume_with(&|| Duration::from_secs(3600), &|_| Duration::from_secs(3600)).await;

    assert!(walked_prefixes(&store).is_empty(), "a shutting-down pool never starts a scan");
    assert!(pool.jmu.lock().discovery_done, "and it still reports the discovery as finished");
}

#[tokio::test]
async fn an_uncertain_discovery_is_scanned_again_until_the_pool_ends() {
    let (pool, store) = pool(4);
    *store.walk_error.lock().unwrap() = true;
    let retries = Arc::new(AtomicU32::new(0));
    let counted = retries.clone();
    let shutting = pool.clone();

    pool.resume_with(&|| Duration::ZERO, &move |_retries| {
        let spent = counted.fetch_add(1, Ordering::SeqCst);
        if spent >= 1 {
            shutting.ctx.cancel();
            return Duration::from_secs(3600);
        }
        Duration::ZERO
    })
    .await;

    assert_eq!(walked_prefixes(&store), vec![BATCH_JOB_PREFIX.to_string(); 2], "the uncertain scan was tried once more before the pool ended");
    assert!(pool.jmu.lock().discovery_done, "a discovery cut short by shutdown is still closed");
}

#[tokio::test]
async fn a_stored_manifest_is_queued_once_and_remembered() {
    let (pool, store) = pool(4);
    write(&store, &manifest("job-1"), &manifest_bytes("job-1"));
    list(&store, &[&manifest("job-1")]);

    let mut admitted: HashSet<String> = HashSet::new();
    assert!(!pool.resume_once(&mut admitted).await, "the manifest was read and queued, so the scan is complete");
    assert_eq!(queued(&pool), vec!["job-1".to_string()], "the job went to the workers");
    assert_eq!(pool.jmu.lock().job_owners["job-1"].state, "queued", "the pool owns it now");
    assert!(admitted.contains(&manifest("job-1")), "its path is remembered as settled");

    assert!(!pool.resume_once(&mut admitted).await, "a second scan finds the same path");
    assert!(queued(&pool).is_empty(), "an already admitted manifest is not queued a second time");
}

#[tokio::test]
async fn a_report_under_the_manifest_prefix_is_not_a_job() {
    let (pool, store) = pool(4);
    list(&store, &[&expire_report("job-1")]);

    let mut admitted: HashSet<String> = HashSet::new();
    assert!(!pool.resume_once(&mut admitted).await, "the reports are read by their own owners, not admitted as jobs");
    assert!(queued(&pool).is_empty(), "no worker was handed a report");
    assert!(admitted.is_empty(), "and the path is not remembered as a job");
}

#[tokio::test]
async fn a_manifest_that_disappeared_between_the_listing_and_the_read_is_settled() {
    let (pool, store) = pool(4);
    list(&store, &[&manifest("job-1")]);

    let mut admitted: HashSet<String> = HashSet::new();
    assert!(!pool.resume_once(&mut admitted).await, "a manifest that is no longer there will not come back on another scan");
    assert!(queued(&pool).is_empty(), "there was nothing to queue");
}

#[tokio::test]
async fn a_manifest_the_server_cannot_understand_is_left_on_disk_and_never_retried() {
    let (pool, store) = pool(4);
    write(&store, &manifest("job-1"), b"SILO-BATCH\x03too-new");
    list(&store, &[&manifest("job-1")]);

    let mut admitted: HashSet<String> = HashSet::new();
    assert!(!pool.resume_once(&mut admitted).await, "another read of the same bytes cannot make them a job");
    assert!(store.documents.lock().unwrap().contains_key(&manifest("job-1")), "an unreadable definition stays on disk for inspection");
    assert!(queued(&pool).is_empty(), "and it is never handed to a worker");
}

#[tokio::test]
async fn a_manifest_that_cannot_be_read_keeps_the_discovery_open_for_another_try() {
    let (pool, store) = pool(4);
    store.bad_reads.lock().unwrap().insert(manifest("job-1"));
    list(&store, &[&manifest("job-1")]);

    let mut admitted: HashSet<String> = HashSet::new();
    assert!(pool.resume_once(&mut admitted).await, "a storage read that failed may succeed on the next scan");
    assert!(queued(&pool).is_empty(), "the job was not queued on the way");
}

#[tokio::test]
async fn a_listing_that_reports_a_broken_key_keeps_the_discovery_open() {
    let (pool, store) = pool(4);
    *store.walk_item_error.lock().unwrap() = true;

    let mut admitted: HashSet<String> = HashSet::new();
    assert!(pool.resume_once(&mut admitted).await, "a key that could not be listed may be listable later");
    assert!(queued(&pool).is_empty(), "the broken key named no job");
}


#[tokio::test]
async fn a_manifest_whose_id_names_this_node_is_queued_here() {
    let (pool, store) = pool(4);
    // This node is the first endpoint of the cluster: an id ending in its index is a job of these workers.
    *pool.app.cells.rt.proxy_endpoints.write() = vec![ProxyEndpoint { endpoint: Endpoint { is_local: true, ..Default::default() }, transport: None }];
    write(&store, &manifest("job-3:0"), &manifest_bytes("job-3:0"));
    list(&store, &[&manifest("job-3:0")]);

    let mut admitted: HashSet<String> = HashSet::new();
    assert!(!pool.resume_once(&mut admitted).await, "the manifest is settled: this node is the one that runs it");
    assert_eq!(queued(&pool), vec!["job-3:0".to_string()], "an id naming this node reaches these workers");
    assert_eq!(pool.jmu.lock().job_owners["job-3:0"].state, "queued", "and this pool owns the job it queued");
}

#[tokio::test]
async fn a_manifest_whose_id_names_another_node_is_not_queued_here() {
    let (pool, store) = pool(4);
    write(&store, &manifest("job-2:0"), &manifest_bytes("job-2:0"));
    list(&store, &[&manifest("job-2:0")]);

    let mut admitted: HashSet<String> = HashSet::new();
    assert!(!pool.resume_once(&mut admitted).await, "the manifest is settled: this node is not the one that runs it");
    assert!(queued(&pool).is_empty(), "a job of another node never reaches these workers");
    assert!(pool.jmu.lock().job_owners.is_empty(), "and this pool takes no ownership of it");
}

#[tokio::test]
async fn a_job_cancelled_before_the_discovery_admits_it_is_never_queued() {
    let (pool, store) = pool(4);
    pool.canceler("job-1", true).expect("an id the discovery has not reached yet can be fenced");
    write(&store, &manifest("job-1"), &manifest_bytes("job-1"));
    list(&store, &[&manifest("job-1")]);

    let mut admitted: HashSet<String> = HashSet::new();
    assert!(!pool.resume_once(&mut admitted).await, "the refusal is final, not an uncertain read");
    assert!(queued(&pool).is_empty(), "the cancelled job was not handed to a worker");
    assert!(admitted.is_empty(), "the refused manifest is not marked as admitted");
    assert_eq!(pool.jmu.lock().job_owners["job-1"].state, "canceled", "the fence stays where it was put");
}

// --- a worker of the pool ---

/// One worker over the queued jobs, stopped once the pool has settled `id`.
async fn worker_runs(pool: &Arc<BatchJobPool>, id: &str) {
    let worker = {
        let pool = pool.clone();
        tokio::spawn(async move { pool.add_worker().await; })
    };
    for _ in 0..400 {
        let settled = pool.jmu.lock().job_owners.get(id).is_some_and(|owner| owner.state == "terminal" || owner.state == "paused");
        if settled { break; }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    pool.worker_kill_ch.send(()).await.expect("the worker still listens for the kill");
    worker.await.expect("a worker asked to stop ends");
}

#[tokio::test]
async fn a_worker_ends_with_the_pool_without_touching_the_queue() {
    let (pool, _store) = pool(4);
    pool.ctx.cancel();

    pool.add_worker().await;

    assert!(queued(&pool).is_empty(), "a worker of a pool that is going away takes no job");
    assert!(pool.jmu.lock().job_owners.is_empty(), "and it leaves no ownership behind");
}

#[tokio::test]
async fn a_worker_ends_when_the_submission_channel_is_gone() {
    let (mut pool, _store) = pool(4);
    let (spare, gone) = tokio::sync::mpsc::channel::<Arc<BatchJobRequest>>(1);
    drop(gone);
    Arc::get_mut(&mut pool).expect("the test holds the only reference to the pool").job_ch = spare;

    pool.add_worker().await;

    assert_eq!(pool.worker_size.load(std::sync::atomic::Ordering::SeqCst), 0, "nothing was asked of the pool while the worker was gone");
}

#[tokio::test]
async fn a_worker_stops_when_the_pool_asks_it_to() {
    let (pool, _store) = pool(4);
    pool.worker_kill_ch.send(()).await.expect("the pool has a slot for the kill");

    pool.add_worker().await;

    assert!(pool.jmu.lock().job_owners.is_empty(), "the worker took no job with it");
}

#[tokio::test]
async fn a_worker_runs_a_queued_job_and_the_pool_remembers_it_as_over() {
    let (pool, _store) = pool(4);
    pool.queue_job(BatchJobRequest { id: "job-1".to_string(), ..Default::default() }).expect("the job is owned");
    let job_ctx = pool.jmu.lock().job_owners["job-1"].req.clone().expect("the owned manifest").ctx.clone();

    worker_runs(&pool, "job-1").await;

    let state = pool.jmu.lock();
    assert_eq!(state.job_owners["job-1"].state, "terminal", "the startup scan has not finished, so the finished job stays fenced");
    assert!(job_ctx.err().is_some(), "the context of a job that is over is cancelled");
}

#[tokio::test]
async fn a_job_whose_progress_cannot_be_read_is_paused_for_another_attempt() {
    let (pool, store) = pool(4);
    store.bad_reads.lock().unwrap().insert(expire_report("job-1"));
    pool.queue_job(BatchJobRequest { id: "job-1".to_string(), expire: Some(BatchJobExpire { bucket: "photos".to_string(), ..Default::default() }), ..Default::default() })
        .expect("the job is owned");

    worker_runs(&pool, "job-1").await;

    let state = pool.jmu.lock();
    let owner = &state.job_owners["job-1"];
    assert_eq!(owner.state, "paused", "a store that could not answer is an outage, not a failed job");
    assert_eq!(owner.retries, 1, "the spent attempt was counted");
    assert!(owner.due.is_some(), "the next attempt has a time of its own");
}

#[tokio::test]
async fn a_job_whose_report_says_it_is_done_is_taken_and_never_restarted() {
    let (pool, store) = pool(4);
    for (id, report, job) in [
        ("repl-1", replicate_report("repl-1"), BatchJobRequest { id: "repl-1".to_string(), replicate: Some(BatchJobReplicateV1::default()), ..Default::default() }),
        ("rot-1", rotate_report("rot-1"), BatchJobRequest { id: "rot-1".to_string(), key_rotate: Some(BatchJobKeyRotateV1::default()), ..Default::default() }),
        ("exp-1", expire_report("exp-1"), BatchJobRequest { id: "exp-1".to_string(), expire: Some(BatchJobExpire { bucket: "photos".to_string(), ..Default::default() }), ..Default::default() }),
    ] {
        write(&store, &report, &finished_report_bytes(&report, id));
        pool.queue_job(job).expect("the job is owned");
        worker_runs(&pool, id).await;
        assert_eq!(pool.jmu.lock().job_owners[id].state, "terminal", "the {id} job ran to nothing: its report already says it is complete");
    }
}

#[tokio::test]
async fn a_worker_that_takes_a_job_the_pool_does_not_own_starts_nothing() {
    let (pool, _store) = pool(4);
    let job = Arc::new(BatchJobRequest { id: "job-9".to_string(), ..Default::default() });

    pool.run_job(&job).await;

    assert!(pool.jmu.lock().job_owners.is_empty(), "a manifest the pool never admitted is not started");
    assert_eq!(pool.worker_size.load(std::sync::atomic::Ordering::SeqCst), 0, "and it adds no worker to the pool");
}

#[tokio::test]
async fn a_pool_that_stops_while_it_reads_manifests_admits_no_more() {
    let (pool, _store) = pool(4);
    let (results_tx, mut results) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(4);
    let ctx = pool.ctx.child();
    ctx.cancel();
    let mut admitted = HashSet::new();

    let incomplete = pool.admit_manifests(&ctx, &mut results, &mut admitted).await;
    drop(results_tx);

    assert!(!incomplete, "a pool that stopped is not left with a discovery it would have to try again");
    assert!(admitted.is_empty() && queued(&pool).is_empty(), "and it queued no job of a manifest it did not read");
}
