use crate::*;
use crate::prelude::*;
use crate::s3_client as s3c;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication;
use s3lite_types::reloc::replication::OBJECT_LOCK_RETENTION_TIMESTAMP;
use s3lite_rt::supervisor::spawn_supervised;
use crate::admin_types;
use crate::bucket_replication::constants::{CREATION_CURRENT, CREATION_STALE, CREATION_UNVERIFIED, MRF_WORKER_AUTO_DEFAULT, MRF_WORKER_MAX_LIMIT, MRF_WORKER_MIN_LIMIT, WORKER_AUTO_DEFAULT, WORKER_MIN_LIMIT};
use crate::bucket_replication::replication_replicate::serr_is;
use crate::bucket_replication::object_replication::ObjectReplication;
use crate::bucket_replication::deleted_object_replication_info::DeletedObjectReplicationInfo;
use crate::bucket_replication::creation_state::CreationState;
use crate::bucket_replication::replication_pool::ReplicationPool;
use crate::bucket_replication::pool_sizing::PoolSizing;
use crate::bucket_replication::proxy_result::ProxyResult;
use crate::bucket_replication::proxied_read::ProxiedRead;
use crate::bucket_replication::proxy_request::ProxyRequest;
use crate::bucket_replication::head_attempt::HeadAttempt;

/// retentionRemovedAtSource reports whether oi carries the shape a removed retention leaves behind.
/// Two representations persist. A retention removed directly on this cluster keeps the object lock
/// keys present with empty values (PutObjectRetentionHandler, cmd/object-handlers.go:3309-3316). A
/// removal that arrived by replication keeps only the retention ordering timestamp, with the mode
/// and retain-until-date keys absent, because restoreRetention and the replica update path write
/// the timestamp alone when the mode is empty (cmd/bucket-object-lock.go:388-399,
/// cmd/object-handlers.go:1782-1797). A present ordering timestamp paired with a non-empty mode is
/// a retention that was set, not removed, and must not be mistaken for one.
pub fn retention_removed_at_source(oi: &ObjectInfo) -> bool {
    let lk_map = CaseInsensitiveMap(&oi.user_defined);
    // Representation (1): an object lock key is present with an empty value.
    for k in [xhttp::AMZ_OBJECT_LOCK_MODE, xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE] {
        let (value, ok) = lk_map.lookup(k);
        if ok && value.is_empty() {
            return true;
        }
    }
    // Representation (2): a recorded retention ordering timestamp with the mode value absent or
    // empty is a removal restoreRetention persisted without the empty public keys.
    if oi.user_defined.contains_key(&format!("{RESERVED_METADATA_PREFIX_LOWER}{OBJECT_LOCK_RETENTION_TIMESTAMP}")) {
        // a mode that is present and empty was answered by the first representation
        let (_, ok) = lk_map.lookup(xhttp::AMZ_OBJECT_LOCK_MODE);
        if !ok {
            return true;
        }
    }
    false
}

/// targetRetentionConfirmedAbsent reports whether the destination version is known to hold no
/// retention. A HEAD response omits retention both when the version has none and when the
/// replication credential lacks s3:GetObjectRetention (cmd/object-handlers.go:942-946), so the
/// comparison in getReplicationAction on its own cannot tell a removal that is already in sync from
/// one the destination still holds. Only NoSuchObjectLockConfiguration, the answer for a version
/// that carries no retention, and a response naming no retention mode count as absent. Everything
/// else is uncertainty and is treated as still present, so that the removal is resent exactly as it
/// is today: a denied or unreachable destination, a mode the SDK returned without recognizing since
/// it does not validate it, and InvalidRequest, which names a bucket with no Object Lock
/// configuration but is also what a destination answers when its own read of that configuration
/// fails (cmd/bucket-object-lock.go:39-50 returns an error with a zero Retention, discarded at
/// cmd/object-handlers.go:3275).
pub async fn target_retention_confirmed_absent(ctx: &Ctx, tgt: &dyn ObjectRetentionGetter, bucket: &str, object: &str, version_id: &str) -> bool {
    let (mode, _) = match tgt.get_object_retention(ctx, bucket, object, version_id).await {
        Err(error) => {
            return s3c::to_error_response(&error).code == "NoSuchObjectLockConfiguration";
        }
        Ok(retention) => retention,
    };
    // An absent or empty mode is no retention. A non-empty mode is retention, whether or not this
    // SDK recognizes it.
    match mode {
        None => true,
        Some(mode) => mode.0.is_empty(),
    }
}

/// replicateObject replicates the specified version of the object to destination bucket
/// The source object is then updated to reflect the replication status.
/// replicateObject replicates a single object version to all applicable targets
/// and returns the per-target replication outcome. Callers that only trigger
/// replication may ignore the return value; the resync path uses it to classify
/// success/failure per target rather than inferring it from the mere existence
/// of the target version.
pub async fn replicate_object(app: &'static AppState, ctx: &Ctx, info: ReplicateObjectInfo, object_api: Arc<dyn ObjectLayer>) -> ReplicatedInfos {
    ObjectReplication { app, ctx: ctx.clone(), object_api, info, status: replication::StatusType::default() }.run().await
}

/// filterReplicationStatusMetadata filters replication status metadata for COPY
pub fn filter_replication_status_metadata(metadata: &HashMap<String, String>) -> std::borrow::Cow<'_, HashMap<String, String>> {
    // Copy on write
    let mut destination: std::borrow::Cow<'_, HashMap<String, String>> = std::borrow::Cow::Borrowed(metadata);
    let mut del_key = |key: &str| {
        if !metadata.contains_key(key) {
            return;
        }
        destination.to_mut().remove(key);
    };

    del_key(xhttp::AMZ_BUCKET_REPLICATION_STATUS);
    drop(del_key);
    destination
}

/// deleteMarkerCreationState re-reads the marker a queued creation task refers
/// to. The version being absent, no longer a marker, or under a version purge
/// makes the creation stale. A failed read is not absence: the caller retries
/// later instead of guessing.
pub async fn delete_marker_creation_state(buckets: &BucketsState, ctx: &Ctx, object_api: Arc<dyn ObjectLayer>, dobj: &DeletedObjectReplicationInfo) -> CreationState {
    let res = object_api.get_object_info(ctx, &dobj.bucket, &dobj.deleted_object.object_name, ObjectOptions {
        version_id: dobj.deleted_object.delete_marker_version_id.clone(),
        versioned: buckets.bucket_versioning_sys.prefix_enabled(&dobj.bucket, &dobj.deleted_object.object_name).await,
        version_suspended: buckets.bucket_versioning_sys.suspended(&dobj.bucket).await,
        ..Default::default()
    }).await;
    let (object_info, error) = match res {
        Ok(object_info) => (object_info, None),
        Err(error) => (object_info_of_err(&error).unwrap_or_default(), Some(error)),
    };
    if serr_is(is_err_object_not_found, &error) || serr_is(is_err_version_not_found, &error) {
        return CREATION_STALE;
    } else if error.is_some() && !serr_is(is_err_method_not_allowed, &error) {
        return CREATION_UNVERIFIED;
    }
    if !object_info.delete_marker {
        return CREATION_STALE;
    }
    if !object_info.version_purge_status.empty() {
        return CREATION_STALE;
    }
    CREATION_CURRENT
}

/// Purge metadata uses COMPLETE; operation statistics and audit use COMPLETED.
pub fn purge_replication_status(status: VersionPurgeStatusType) -> replication::StatusType {
    if replication::StatusType(status.0.clone()) == *replication::COMPLETED_LEGACY {
        return replication::COMPLETED.clone();
    }
    replication::StatusType(status.0)
}

/// The worker counts (regular, failed objects) that a priority starts with.
pub(super) fn workers_of_priority(priority: &str) -> (usize, usize) {
    match priority {
        "fast" => (WORKER_MAX_LIMIT, MRF_WORKER_MAX_LIMIT),
        "slow" => (WORKER_MIN_LIMIT, MRF_WORKER_MIN_LIMIT),
        _ => (WORKER_AUTO_DEFAULT, MRF_WORKER_AUTO_DEFAULT),
    }
}

/// A worker count below the maximum, when there is one.
pub(super) fn capped(workers: usize, max_workers: usize) -> usize {
    if max_workers > 0 && workers > max_workers { max_workers } else { workers }
}

/// NewReplicationPool creates a pool of replication workers of specified size
pub fn new_replication_pool(ctx: Ctx, object_layer: Arc<dyn ObjectLayer>, options: ReplicationPoolOpts, stats: Arc<ReplicationStats>, app: &'static AppState) -> Arc<ReplicationPool> {
    let sizing = PoolSizing::of(&options);
    let pool = Arc::new_cyclic(|me| ReplicationPool::new(ctx.clone(), object_layer.clone(), &sizing, stats, app, me.clone()));
    pool.resize_lrg_workers(sizing.max_l_workers, 0);
    pool.resize_workers(sizing.workers, 0);
    pool.resize_failed_workers(sizing.failed_workers);
    spawn_pool_routines(&pool, &ctx, object_layer);
    pool
}

/// The three long-lived routines of the pool, supervised: a panic restarts the routine instead of ending it.
fn spawn_pool_routines(pool: &Arc<ReplicationPool>, ctx: &Ctx, object_layer: Arc<dyn ObjectLayer>) {
    let (routine_pool, routine_ctx) = (pool.clone(), ctx.clone());
    spawn_supervised("replication resync persist", ctx.to_token(), move || {
        let (routine_pool, routine_ctx, object_layer) = (routine_pool.clone(), routine_ctx.clone(), object_layer.clone());
        async move { routine_pool.resyncer.persist_to_disk(&routine_ctx, object_layer).await }
    });
    let routine_pool = pool.clone();
    spawn_supervised("replication processMRF", ctx.to_token(), move || routine_pool.clone().process_mrf());
    let routine_pool = pool.clone();
    spawn_supervised("replication persistMRF", ctx.to_token(), move || routine_pool.clone().persist_mrf());
}

/// The statistics routine of a node: it keeps the moving averages of the transfers up to date until
/// the context it was started with ends, like the routines of the pool next to it.
async fn track_replication_stats(stats: Arc<ReplicationStats>, ctx: Ctx) {
    tokio::select! {
        _ = stats.track_ewma() => {}
        _ = ctx.cancelled() => {}
    }
}

pub fn queue_replicate_deletes_wrapper(replication: &ReplState, mut doi: DeletedObjectReplicationInfo, existing_object_resync: ResyncDecision) {
    let Some(targets) = &existing_object_resync.targets else {
        return;
    };
    for (arn, target) in targets.iter().filter(|(_, target)| target.replicate) {
        doi.reset_id = target.reset_id.clone();
        doi.target_arn = arn.clone();
        // no pool, no queue
        for pool in replication.pool_now().iter() {
            pool.queue_replica_delete_task(doi.clone());
        }
    }
}

pub fn init_background_replication(app: &'static AppState, ctx: Ctx, object_api: Arc<dyn ObjectLayer>) {
    let stats = new_replication_stats(app, &ctx, object_api.clone());
    install_replication_scheduling(app);
    let replication = &app.repl;
    let pool: Arc<dyn ReplicationPoolHandle> = new_replication_pool(ctx.clone(), object_api, app.host_ports().api.snapshot().get_replication_opts(), stats.clone(), app);
    replication.replication_pool.set(Some(pool));
    replication.replication_stats.svc_set(Some(stats.clone() as Arc<dyn ReplicationStatsHandle>));
    spawn_supervised("replication stats EWMA", ctx.to_token(), move || track_replication_stats(stats.clone(), ctx.clone()));
}

/// get Reader from replication target if active-active replication is in place and
/// this node returns a 404
pub async fn proxy_get_to_replication_target(config: HostPorts<'static>, replication: &ReplState, request: &ProxyRequest<'_>, range: Option<&HTTPRangeSpec>, headers: ::http::HeaderMap) -> (Option<GetObjectReader>, ProxyResult, Option<Error>) {
    let (client, object_info, proxy) = proxy_head_to_rep_target(replication, request, range).await;
    if !proxy.proxy {
        return (None, proxy, None);
    }
    let proxied = ProxiedRead { config, request, range, headers, client: client.unwrap() };
    match proxied.reader(object_info).await {
        Ok(reader) => (Some(reader), ProxyResult { proxy: true, ..Default::default() }, None),
        Err(error) => (None, proxy, Some(error)),
    }
}

pub async fn get_proxy_targets(app: &'static AppState, ctx: &Ctx, bucket: &str, object: &str, options: &ObjectOptions) -> admin_types::BucketTargets {
    if options.version_suspended || options.proxy_request || options.proxy_header_set {
        return admin_types::BucketTargets::default();
    }
    let config = match get_replication_config(&app.buckets, ctx, bucket).await {
        Ok(Some(config)) => config,
        Ok(None) => return admin_types::BucketTargets::default(),
        Err(error) => {
            repl_log_once_if(ctx, error, bucket, &[]);
            return admin_types::BucketTargets::default();
        }
    };
    let topts = replication::ObjectOpts { name: object.to_string(), ..Default::default() };
    let targets = config.filter_target_arns(&topts).iter().map(|arn| app.repl.targets().get_remote_bucket_target_by_arn(ctx, bucket, arn)).collect();
    admin_types::BucketTargets { targets, ..Default::default() }
}

// `s3c::Object` implements io::Reader inside the s3lite-s3client crate (orphan rule).

pub async fn proxy_head_to_rep_target(replication: &ReplState, request: &ProxyRequest<'_>, range: Option<&HTTPRangeSpec>) -> (Option<Arc<TargetClient>>, ObjectInfo, ProxyResult) {
    // this option is set when active-active replication is in place between site A -> B,
    // and site B does not have the object yet.
    if request.is_proxied() {
        // true only when site B sets SrvSourceProxyRequest header
        return (None, ObjectInfo::default(), ProxyResult::default());
    }
    let mut last_error: Option<Arc<Error>> = None;
    for target in request.targets.targets.iter() {
        match request.attempt(replication, target, range).await {
            HeadAttempt::Found(client, info) => return (Some(client), info, ProxyResult { proxy: true, ..Default::default() }),
            HeadAttempt::InvalidRange(error) => return (None, ObjectInfo::default(), ProxyResult { err: Some(error), ..Default::default() }),
            HeadAttempt::Failed(error) => last_error = Some(error),
            HeadAttempt::Skipped => {}
        }
    }
    (None, ObjectInfo::default(), ProxyResult { err: last_error, ..Default::default() })
}

/// get object info from replication target if active-active replication is in place and
/// this node returns a 404
pub async fn proxy_head_to_replication_target(replication: &ReplState, request: &ProxyRequest<'_>, range: Option<&HTTPRangeSpec>) -> (ObjectInfo, ProxyResult) {
    let (_, info, proxy) = proxy_head_to_rep_target(replication, request, range).await;
    (info, proxy)
}

#[cfg(test)]
mod tests;
