use crate::*;
use crate::prelude::*;
use crate::s3_client as s3c;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication;
use crate::internal::crypto;
use s3lite_types::reloc::replication::{
    REPLICATION_TIMESTAMP,
    target_reset_header,
};
use crate::s3_client::pkg::tags;
use crate::bucket_replication::constants::RESYNC_WORKER_CNT;
use crate::bucket_replication::target_replication::replicate_object;
use crate::bucket_replication::deleted_object_replication_info::DeletedObjectReplicationInfo;
use crate::bucket_replication::proxy_result::ProxyResult;
use crate::bucket_replication::proxy_request::ProxyRequest;
use crate::bucket_replication::tagging_proxy_target::TaggingProxyTarget;
use crate::bucket_replication::tagging_proxy::TaggingProxy;
use crate::bucket_replication::err_resync_canceled::ErrResyncCanceled;
use crate::bucket_replication::resync_results::ResyncResults;

pub async fn schedule_replication(app: &'static AppState, ctx: &Ctx, oi: ObjectInfo, dsc: ReplicateDecision, op_type: replication::Type) {
    let synchronous = dsc.synchronous();
    let ri = replicate_object_info_of(&oi, dsc, op_type);
    if synchronous
        && let Some(object_layer) = app.infra.objects.clone() {
        replicate_object(app, ctx, ri, object_layer).await;
    } else {
        app.repl.pool().await.unwrap().queue_replica_task(ri);
    }
}

fn replicate_object_info_of(oi: &ObjectInfo, dsc: ReplicateDecision, op_type: replication::Type) -> ReplicateObjectInfo {
    let mut state = oi.replication_state();
    state.replicate_decision_str = dsc.string();
    let mut info = ReplicateObjectInfo {
        name: oi.name.clone(),
        size: oi.size,
        actual_size: oi.get_actual_size().unwrap_or_default(),
        bucket: oi.bucket.clone(),
        version_id: oi.version_id.clone(),
        e_tag: oi.e_tag.clone(),
        mod_time: oi.mod_time,
        replication_status: oi.replication_status.clone(),
        replication_status_internal: oi.replication_status_internal.clone(),
        delete_marker: oi.delete_marker,
        version_purge_status_internal: oi.version_purge_status_internal.clone(),
        version_purge_status: oi.version_purge_status.clone(),
        replication_state: state,
        op_type,
        user_tags: oi.user_tags.clone(),
        ssec: crypto::SSEC.is_encrypted(&oi.user_defined),
        ..Default::default()
    };
    info.target_statuses = replication_statuses_map(&oi.replication_status_internal);
    info.target_purge_statuses = version_purge_statuses_map(&oi.version_purge_status_internal);
    info.replication_timestamp = replication_timestamp_of(oi);
    if info.ssec {
        info.checksum = oi.checksum.clone();
    }
    info.dsc = dsc;
    info
}

fn replication_timestamp_of(oi: &ObjectInfo) -> Timestamp {
    let stamp = oi.user_defined.get(&format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICATION_TIMESTAMP}")).map_or("", std::string::String::as_str);
    parse_rfc3339_nano(stamp).unwrap_or_default()
}

/// readTaggingProxyTargets authorizes all present replicas before returning any tags or allowing any mutation.
pub async fn read_tagging_proxy_targets(auth: &AuthCtx<'_>, request: &ProxyRequest<'_>, request_head: &ReqHead, action: crate::pkg::policy::Action) -> (Vec<TaggingProxyTarget>, ProxyResult, APIErrorCode) {
    TaggingProxy { auth, request, request_head, action }.read_targets().await
}

/// proxyTaggingToRepTarget proxies tagging requests to remote targets for
/// active-active replicated setups.
pub async fn proxy_tagging_to_rep_target(auth: &AuthCtx<'_>, request: &ProxyRequest<'_>, tags: Option<&tags::Tags>, request_head: &ReqHead, action: crate::pkg::policy::Action) -> (ProxyResult, APIErrorCode) {
    if request.is_proxied() {
        return (ProxyResult::default(), ERR_NONE);
    }
    let (targets, proxy, auth_error) = read_tagging_proxy_targets(auth, request, request_head, action).await;
    if auth_error != ERR_NONE || proxy.err.is_some() {
        return (proxy, auth_error);
    }

    // var wg sync.WaitGroup -> join_all
    let write_errors: Vec<Option<Error>> = futures::future::join_all(targets.iter().map(|target| request.write_tags(target, tags))).await;
    if write_errors.iter().any(Option::is_none) {
        return (proxy, ERR_NONE);
    }
    let last_error = write_errors.into_iter().last().flatten();
    (ProxyResult { err: last_error.map(Arc::new), ..Default::default() }, ERR_NONE)
}

/// proxyGetTaggingToRepTarget proxies get tagging requests to remote targets for
/// active-active replicated setups.
pub async fn proxy_get_tagging_to_rep_target(auth: &AuthCtx<'_>, request: &ProxyRequest<'_>, request_head: &ReqHead, action: crate::pkg::policy::Action) -> (Option<tags::Tags>, ProxyResult, APIErrorCode) {
    if request.is_proxied() {
        return (None, ProxyResult::default(), ERR_NONE);
    }
    let (targets, proxy, auth_error) = read_tagging_proxy_targets(auth, request, request_head, action).await;
    if auth_error != ERR_NONE || proxy.err.is_some() {
        return (None, proxy, auth_error);
    }
    (targets[0].tags.clone(), proxy, ERR_NONE)
}

pub fn schedule_replication_delete(repl: &ReplState, _ctx: &Ctx, dv: DeletedObjectReplicationInfo, _o: Arc<dyn ObjectLayer>) {
    if let Some(pool) = repl.pool_now() {
        pool.queue_replica_delete_task(dv.clone());
    }
    // ReplicationStats.Update is async in the port (site replication stats); this function is not, so the updates run as a task.
    if let Some(stats) = repl.stats_now() {
        let bucket = dv.bucket.clone();
        let infos: Vec<ReplicatedTargetInfo> = dv.deleted_object.replication_state.targets.keys().map(|arn| ReplicatedTargetInfo { arn: arn.clone(), size: 0, duration: Duration::from_secs(0), op_type: replication::DELETE_REPLICATION_TYPE, ..Default::default() }).collect();
        tokio::spawn(async move {
            for ri in infos.iter() {
                stats.update(&bucket, ri, replication::PENDING.clone(), replication::StatusType("".to_string())).await;
            }
        });
    }
}

/// The key under which a server of `vendor` stored the reset mark of an object before the marks were kept per target. It is
/// a stored name, so it is spelled as the profile spells what it persists, not as the product names its headers.
fn legacy_reset_status_key(vendor: &s3lite_kernel::domain::kernel::vendor::Vendor) -> String {
    format!("{}Replication-Reset-Status", vendor.header_prefix_canonical())
}

pub fn resync_target(oi: &ObjectInfo, arn: &str, reset_id: &str, reset_before_date: Timestamp, tgt_status: &replication::StatusType) -> ResyncTargetDecision {
    resync_target_for(s3lite_kernel::domain::kernel::vendor::active(), oi, arn, reset_id, reset_before_date, tgt_status)
}

/// [`resync_target`] for the objects of a volume written under `vendor`.
fn resync_target_for(vendor: &s3lite_kernel::domain::kernel::vendor::Vendor, oi: &ObjectInfo, arn: &str, reset_id: &str, reset_before_date: Timestamp, tgt_status: &replication::StatusType) -> ResyncTargetDecision {
    let mut reader = ResyncTargetDecision {
        reset_id: reset_id.to_string(),
        reset_before_date: reset_before_date,
        ..Default::default()
    };
    let rs = match oi.user_defined.get(&target_reset_header(arn)) {
        Some(rs) => Some(rs),
        None => oi.user_defined.get(&legacy_reset_status_key(vendor)), // for backward compatibility
    };
    let Some(rs) = rs else {
        // existing object replication is enabled and object version is unreplicated so far.
        if !reset_id.is_empty() && oi.mod_time < reset_before_date {
            // trigger replication if a replication reset requested
            reader.replicate = true;
            return reader;
        }
        // For existing object reset - this condition is needed
        reader.replicate = tgt_status.0.is_empty();
        return reader;
    };
    if reset_id.is_empty() || reset_before_date == *TIME_SENTINEL {
        // no reset in progress
        return reader;
    }

    // if already replicated.clone(), return true if a new reset was requested.
    let splits: Vec<&str> = rs.splitn(2, ';').collect();
    if splits.len() != 2 {
        return reader;
    }
    let new_reset = splits[1] != reset_id;
    if !new_reset && *tgt_status == *replication::COMPLETED {
        // already replicated and no reset requested
        return reader;
    }
    reader.replicate = new_reset && oi.mod_time < reset_before_date;
    reader
}

pub fn newresyncer(app: &'static AppState) -> ReplicationResyncer {
    let (worker_ch, worker_ch_rx) = tokio::sync::mpsc::channel::<()>(RESYNC_WORKER_CNT);
    let rs = ReplicationResyncer {
        status_map: parking_lot::Mutex::new(HashMap::new()),
        worker_size: RESYNC_WORKER_CNT,
        cancel_resyncs: parking_lot::Mutex::new(HashMap::new()),
        worker_ch: worker_ch,
        worker_ch_rx: Arc::new(tokio::sync::Mutex::new(worker_ch_rx)),
        rw_mutex: tokio::sync::RwLock::new(()),
        app,
    };
    for _i in 0..rs.worker_size {
        let _ = rs.worker_ch.try_send(());
    }
    rs
}

/// startResyncResults starts a task that applies every received result with apply. Injecting the
/// apply action keeps the shutdown ordering in finish() testable.
pub fn start_resync_results(apply: Arc<dyn Fn(TargetReplicationResyncStatus) -> futures::future::BoxFuture<'static, ()> + Send + Sync>) -> ResyncResults {
    let (sender, mut receiver) = tokio::sync::mpsc::channel::<TargetReplicationResyncStatus>(1);
    let wg = tokio::spawn(async move {
        while let Some(status) = receiver.recv().await {
            apply(status).await;
        }
    });
    ResyncResults {
        ch: Some(sender),
        wg: Some(wg),
    }
}

/// User cancellation is terminal; interrupted completion remains retryable.
pub fn final_resync_status(status: ResyncStatusType, cause: Option<&Error>) -> ResyncStatusType {
    if let Some(cause) = cause
        && cause.is::<ErrResyncCanceled>() {
            return RESYNC_CANCELED;
        }
    if status == RESYNC_COMPLETED && cause.is_some() {
        return RESYNC_FAILED;
    }
    status
}

/// resyncTargetSucceeded reports whether this object (or delete) actually
/// replicated to the target, from the target's own outcome. A version purge
/// reports success through VersionPurgeStatus, not ReplicationStatus. For an
/// object or delete marker, success requires a Completed status; a retained
/// error is a real failure unless it is the benign duplicate 412 the
/// destination returns when it already holds this exact ETag and version, which
/// replicateAll deliberately keeps Completed.
pub fn resync_target_succeeded(target: &ReplicatedTargetInfo, roi: &ReplicateObjectInfo) -> bool {
    if !roi.version_purge_status.empty() {
        return target.version_purge_status == *replication::VERSION_PURGE_COMPLETE;
    }
    if target.replication_status != *replication::COMPLETED {
        return false;
    }
    match &target.err {
        None => true,
        Some(error) => s3c::to_error_response(error).code == "PreconditionFailed",
    }
}

/// resyncResultFor derives the resync outcome for target arn from the aggregate
/// replication result of a single object (or delete). The target counts as a
/// success only when its own replication Completed without error - not when the
/// target version merely exists. A target that Failed, errored, or was not
/// attempted for this object (its arn absent from the result) counts as a
/// failure, and the failed byte count is recorded (previously always zero).
pub fn resync_result_for(rinfos: &ReplicatedInfos, arn: &str, roi: &ReplicateObjectInfo) -> TargetReplicationResyncStatus {
    let mut state = TargetReplicationResyncStatus { object: roi.name.clone(), bucket: roi.bucket.clone(), ..Default::default() };
    for target in rinfos.targets.iter() {
        if target.arn != arn {
            continue;
        }
        if resync_target_succeeded(target, roi) {
            let mut sz = target.size;
            if sz == 0 {
                sz = roi.size;
            }
            state.replicated_count += 1;
            state.replicated_size += sz;
        } else {
            state.failed_count += 1;
            state.failed_size += roi.size;
        }
        return state;
    }
    // arn was not attempted for this object: a resync that cannot confirm the
    // object reached the target is not a success.
    state.failed_count += 1;
    state.failed_size += roi.size;
    state
}

#[cfg(test)]
mod tests;
