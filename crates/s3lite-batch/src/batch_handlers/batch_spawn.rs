use crate::prelude::{Error, Result};
use crate::{
    AppState, BATCH_EXPIRE_FORMAT, BATCH_EXPIRE_VERSION, BATCH_EXPIRE_VERSION_V1,
    BATCH_KEY_ROTATE_VERSION, BATCH_KEY_ROTATE_VERSION_V1, BATCH_KEY_ROTATION_FORMAT,
    BatchError, BatchReplicationJobError, BucketOptions, HostPorts, ObjectInfo, ObjectLayer,
    admin_types, is_err_bucket_not_found, put_replication_opts,
};
use std::sync::Arc;
use std::time::Duration;
use crate::s3_client as s3c;
use s3lite_ctx::Ctx;
use s3lite_rt::supervisor::spawn_supervised;
use crate::batch_handlers::constants::{BATCH_REPL_FORMAT, BATCH_REPL_VERSION, BATCH_REPL_VERSION_V1};
use crate::batch_handlers::batch_job_request::BatchJobRequest;
use crate::batch_handlers::batch_job_pool_state::BatchJobPoolState;
use crate::batch_handlers::batch_job_pool::BatchJobPool;
use crate::batch_handlers::batch_random_wait::BatchRandomWait;

// What a job kind saves: the format and version of its report file, and the version of its progress record.
pub(super) fn report_layout_of(job_type: &admin_types::BatchJobType) -> Option<(u16, u16, i64)> {
    if *job_type == admin_types::BATCH_JOB_REPLICATE {
        Some((BATCH_REPL_FORMAT, BATCH_REPL_VERSION, BATCH_REPL_VERSION_V1 as i64))
    } else if *job_type == admin_types::BATCH_JOB_KEY_ROTATE {
        Some((BATCH_KEY_ROTATION_FORMAT as u16, BATCH_KEY_ROTATE_VERSION as u16, BATCH_KEY_ROTATE_VERSION_V1 as i64))
    } else if *job_type == admin_types::BATCH_JOB_EXPIRE {
        Some((BATCH_EXPIRE_FORMAT as u16, BATCH_EXPIRE_VERSION as u16, BATCH_EXPIRE_VERSION_V1 as i64))
    } else {
        None
    }
}

// Whether the bucket of this cluster has versioning, if it exists.
pub(super) async fn local_bucket_versioning(ctx: &Ctx, object_layer: &dyn ObjectLayer, bucket: &str) -> Result<bool> {
    match object_layer.get_bucket_info(ctx, bucket, BucketOptions::default()).await {
        Ok(info) => Ok(info.versioning),
        Err(error) if is_err_bucket_not_found(&error) => {
            let description = format!("The specified bucket {bucket} does not exist");
            Err(BatchReplicationJobError::new("NoSuchSourceBucket", description, ::http::StatusCode::NOT_FOUND).into())
        }
        Err(error) => Err(error),
    }
}

// Whether the bucket at the remote end has versioning, if it exists.
pub(super) async fn remote_bucket_versioning(ctx: &Ctx, core: &s3c::Core, bucket: &str) -> Result<bool> {
    match core.get_bucket_versioning(ctx, bucket).await {
        Ok(versioning) => Ok(versioning.enabled()),
        Err(error) if s3c::to_error_response(&error).code == "NoSuchBucket" => {
            let description = "The specified target bucket does not exist".to_string();
            Err(BatchReplicationJobError::new("NoSuchTargetBucket", description, ::http::StatusCode::NOT_FOUND).into())
        }
        Err(error) => Err(error),
    }
}

// An invalid manifest error with the detail of what is wrong.
pub(super) fn invalid_manifest(detail: impl std::fmt::Display) -> Error {
    Error::from(BatchError::InvalidBatchJobManifest).context(format!("{}: {}", BatchError::InvalidBatchJobManifest, detail))
}

pub(crate) async fn batch_replication_opts(config: HostPorts<'static>, ctx: &Ctx, obj_info: &ObjectInfo) -> Result<(s3c::PutObjectOptions, bool)> {
    // TODO: support custom storage class for remote replication
    let (mut put_opts, is_mp) = put_replication_opts(config, ctx, "", obj_info).await?;
    put_opts.internal = s3c::AdvancedPutOptions {
        source_version_id: obj_info.version_id.clone(),
        source_m_time: obj_info.mod_time,
        source_e_tag: obj_info.e_tag.clone(),
        replication_request: true,
        ..Default::default()
    };
    Ok((put_opts, is_mp))
}

// newBatchJobPool creates a pool of job manifest workers of specified size whose jobs work on the given state.
pub fn new_batch_job_pool(ctx: Ctx, object_layer: Arc<dyn ObjectLayer>, workers: i64, app: &'static AppState) -> Arc<BatchJobPool> {
    let (job_ch, job_ch_rx) = tokio::sync::mpsc::channel::<Arc<BatchJobRequest>>(10000);
    let (worker_kill_ch, worker_kill_rx) = tokio::sync::mpsc::channel::<()>(std::cmp::max(workers, 1) as usize);
    let pool = Arc::new(BatchJobPool { host: app.host_ports(), 
        ctx,
        obj_layer: object_layer,
        mu: parking_lot::Mutex::new(()),
        job_ch,
        job_ch_rx: Arc::new(tokio::sync::Mutex::new(job_ch_rx)),
        jmu: parking_lot::Mutex::new(BatchJobPoolState::default()),
        worker_kill_ch,
        worker_kill_rx: Arc::new(tokio::sync::Mutex::new(worker_kill_rx)),
        worker_size: std::sync::atomic::AtomicI64::new(0),
        app,
    });
    pool.resize_workers(workers);
    spawn_retry_loop(&pool);

    let random_wait: Arc<dyn Fn() -> Duration + Send + Sync> = Arc::new(|| {
        // randomWait depends on the number of nodes to avoid triggering resume and cleanups at the same time.
        Duration::from_secs_f64(rand::random::<f64>() * (app.host_ports().node.endpoints().n_endpoints() as f64) * 3600.0)
    });

    spawn_resume_and_cleanup(&pool, random_wait);

    pool
}

/// The retry loop of the pool, supervised: a panic restarts it.
fn spawn_retry_loop(pool: &Arc<BatchJobPool>) {
    let pool_handle = pool.clone();
    spawn_supervised("batch retry loop", pool.ctx.to_token(), move || {
        let pool_handle = pool_handle.clone();
        async move { pool_handle.retry_loop().await }
    });
}

/// Resume runs once (a restart after a panic must not resume the jobs again); the report cleanup loops.
pub fn spawn_resume_and_cleanup(pool: &Arc<BatchJobPool>, random_wait: BatchRandomWait) {
    let (pool_handle, resumed) = (pool.clone(), Arc::new(std::sync::atomic::AtomicBool::new(false)));
    spawn_supervised("batch resume and report cleanup", pool.ctx.to_token(), move || {
        let (pool_handle, resumed, wait) = (pool_handle.clone(), resumed.clone(), random_wait.clone());
        async move {
            if !resumed.swap(true, std::sync::atomic::Ordering::SeqCst) {
                pool_handle.resume(&*wait).await;
            }
            pool_handle.cleanup_reports(&*wait).await;
        }
    });
}

/// One job worker of the pool, supervised: a panic restarts it.
pub(super) fn spawn_batch_worker(pool: &Arc<BatchJobPool>) {
    let pool_handle = pool.clone();
    spawn_supervised("batch job worker", pool.ctx.to_token(), move || {
        let pool_handle = pool_handle.clone();
        async move { pool_handle.add_worker().await }
    });
}

pub fn lookup_style(text: &str) -> s3c::BucketLookupType {
    match text {
        "on" => s3c::BUCKET_LOOKUP_PATH,
        "off" => s3c::BUCKET_LOOKUP_DNS,
        _ => s3c::BUCKET_LOOKUP_AUTO,
    }
}

#[cfg(test)]
#[path = "batch_spawn_tests.rs"]
mod batch_spawn_tests;
