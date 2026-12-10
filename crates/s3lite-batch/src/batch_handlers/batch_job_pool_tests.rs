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

#[path = "batch_job_pool_tests/job_removed_tests.rs"]
mod job_removed_tests;
#[path = "batch_job_pool_tests/manifest_job_tests.rs"]
mod manifest_job_tests;
