use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication;
use crate::admin_types;
use s3lite_types::reloc::usage_cache::ReplicationConfig;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::domain::kernel::pathx;
use crate::bucket_replication::constants::REPLICATE_ILM_DELETE;
use crate::bucket_replication::replication_replicate::{check_replicate_delete, t_is_zero};
use crate::bucket_replication::target_resync::schedule_replication_delete;
use crate::bucket_replication::delete_check::DeleteCheck;
use crate::bucket_replication::deleted_object_replication_info::DeletedObjectReplicationInfo;
use crate::bucket_replication::replication_diff::ReplicationDiff;
use crate::bucket_replication::replication_heal::ReplicationHeal;

/// objectNeedsResyncForARN reports whether roi must be resynced for target arn
/// specifically. The resync worker pool is scoped to a single target (opts.arn),
/// so an object that only qualifies for a different target must be skipped here:
/// admitting it would replicate it for arn's peers only, leaving arn absent from
/// the per-object result, which resyncResultFor then (correctly, but
/// misleadingly) counts as a failure for arn - an object arn was never
/// responsible for. Only opts.arn carries this resync's ResetID, and that reset
/// is already folded into its per-target decision, so the per-target check both
/// scopes dispatch and honors the reset.
pub fn object_needs_resync_for_arn(roi: &ReplicateObjectInfo, arn: &str) -> bool {
    roi.existing_obj_resync.must_resync_target(arn)
}

/// The status of a resync that is about to start.
pub(super) fn pending_resync_status(options: &ResyncOpts) -> TargetReplicationResyncStatus {
    TargetReplicationResyncStatus {
        resync_id: options.resync_id.clone(),
        resync_before_date: options.resync_before,
        start_time: utc_now(),
        resync_status: RESYNC_PENDING,
        bucket: options.bucket.clone(),
        ..Default::default()
    }
}

/// Whether the resync of a target is to be resumed: it failed, or it did not finish.
pub(super) fn is_resumable(state: &TargetReplicationResyncStatus) -> bool {
    state.resync_status == RESYNC_FAILED || state.resync_status == RESYNC_STARTED || state.resync_status == RESYNC_PENDING
}

/// load bucket resync metadata from disk
pub async fn load_bucket_resync_metadata(_ctx: &Ctx, bucket: &str, obj_api: Arc<dyn ObjectLayer>) -> Result<BucketReplicationResyncStatus> {
    let mut status = new_bucket_resync_status(bucket);
    let resync_dir_path = pathx::join(&[BUCKET_META_PREFIX, bucket, REPLICATION_DIR]);
    let data = match read_config(&GLOBAL_CONTEXT, &obj_api, &path_join(&[&resync_dir_path, RESYNC_FILE_NAME])).await {
        Ok(data) => data,
        Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) => Vec::new(),
        Err(error) => return Err(error),
    };
    if data.is_empty() {
        // Seems to be empty.
        return Ok(status);
    }
    read_resync_meta(&mut status, &data)?;
    Ok(status)
}

/// Reads the file of the resync status: a header of the format and the version, then the status.
pub(super) fn read_resync_meta(status: &mut BucketReplicationResyncStatus, data: &[u8]) -> Result<()> {
    if data.len() <= 4 {
        return Err(anyhow!("replication resync: no data"));
    }
    // Read resync meta header
    let format = u16::from_le_bytes([data[0], data[1]]);
    if format as i32 != RESYNC_META_FORMAT {
        return Err(anyhow!("resyncMeta: unknown format: {format}"));
    }
    let version = u16::from_le_bytes([data[2], data[3]]);
    if version as i32 != RESYNC_META_VERSION {
        return Err(anyhow!("resyncMeta: unknown version: {version}"));
    }
    // OK, parse data.
    status.unmarshal_msg(&data[4..])?;

    if status.version != RESYNC_META_VERSION_V1 {
        return Err(anyhow!("unexpected resync meta version: {}", status.version));
    }
    Ok(())
}

// save resync status to resync.bin
pub async fn save_resync_status(ctx: &Ctx, bucket: &str, brs: &BucketReplicationResyncStatus, object_api: Arc<dyn ObjectLayer>) -> Result<()> {
    let mut data: Vec<u8> = vec![0u8; 4];

    // Initialize the resync meta header.
    data[0..2].copy_from_slice(&(RESYNC_META_FORMAT as u16).to_le_bytes());
    data[2..4].copy_from_slice(&(RESYNC_META_VERSION as u16).to_le_bytes());

    let buffer = brs.marshal_msg(data).unwrap_or_default(); // the encoders of the status cannot fail

    let config_file = pathx::join(&[BUCKET_META_PREFIX, bucket, REPLICATION_DIR, RESYNC_FILE_NAME]);
    save_config(ctx, &object_api, &config_file, &buffer).await
}

//// getReplicationDiff returns un-replicated objects in a channel.
/// If a non-nil channel is returned it must be consumed fully or
/// the provided context must be canceled.
pub async fn get_replication_diff(app: &'static AppState, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>, bucket: &str, options: admin_types::ReplDiffOpts) -> Result<tokio::sync::mpsc::Receiver<admin_types::DiffInfo>> {
    let config = get_replication_config(&app.buckets, ctx, bucket).await.inspect_err(|error| repl_log_once_if(ctx, error, bucket, &[]))?;
    let targets = app.repl.targets().list_bucket_targets(ctx, bucket).inspect_err(|error| repl_log_if(ctx, error, &[]))?;

    let (walked, walk_rx) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(10);
    obj_api.walk(ctx, BucketPrefix::new(bucket, &options.prefix), walked, WalkOptions::default()).await.inspect_err(|error| repl_log_if(ctx, error, &[]))?;
    let diff = ReplicationDiff { app, ctx: ctx.clone(), bucket: bucket.to_string(), options, config: ReplicationConfig { config, remotes: Some(targets) } };
    let (diff_ch, diff_rx) = tokio::sync::mpsc::channel::<admin_types::DiffInfo>(4000);
    tokio::spawn(diff.run(walk_rx, diff_ch));
    Ok(diff_rx)
}

// QueueReplicationHeal is a wrapper for queueReplicationHeal
pub async fn queue_replication_heal(app: &'static AppState, ctx: &Ctx, bucket: &str, oi: ObjectInfo, retry_count: i32) {
    // ignore modtime zero objects
    if t_is_zero(&oi.mod_time) {
        return;
    }
    let rcfg = match get_replication_config(&app.buckets, ctx, bucket).await {
        Err(error) => {
            repl_log_once_if(ctx, error, bucket, &[]);
            return;
        }
        Ok(rcfg) => rcfg,
    };
    let tgts = app.repl.targets().list_bucket_targets(ctx, bucket).ok();
    enqueue_replication_heal_in(app, ctx, oi, ReplicationConfig {
        config: rcfg,
        remotes: tgts,
    }, retry_count).await;
}

/// queueReplicationHeal enqueues objects that failed replication OR eligible for resyncing through
/// an ongoing resync operation or via existing objects replication configuration setting.
pub async fn enqueue_replication_heal_in(app: &'static AppState, _ctx: &Ctx, oi: ObjectInfo, rcfg: ReplicationConfig, retry_count: i32) -> ReplicateObjectInfo {
    // ignore modtime zero objects
    if t_is_zero(&oi.mod_time) || is_veeam_sosapi_object(&oi.name) || rcfg.config.is_none() || rcfg.remotes.is_none() {
        return ReplicateObjectInfo::default();
    }
    let mut heal = ReplicationHeal { app, info: get_heal_replicate_object_info(app, oi.clone(), &rcfg).await, retry_count };
    heal.info.retry_count = retry_count as u32;
    // early return if replication already done, otherwise we need to determine if this
    // version is an existing object that needs healing.
    let done = oi.replication_status == *replication::COMPLETED && oi.version_purge_status.empty() && !heal.info.existing_obj_resync.must_resync();
    if !heal.info.dsc.replicate_any() || done {
        return heal.info;
    }
    heal.queue().await;
    heal.info
}

/// Sends the item unless the context is canceled first. Returns whether it was sent.
pub async fn send_unless_canceled<T>(channel: &tokio::sync::mpsc::Sender<T>, item: T, ctx: &Ctx) -> bool {
    tokio::select! {
        _ = channel.send(item) => true,
        _ = ctx.cancelled() => false,
    }
}

/// Sends the failed objects of the bucket (of all buckets when empty) until the context is canceled.
pub(super) async fn send_mrf_reports(mrf_rec: MRFReplicateEntries, (bucket, node_name): (String, String), mrf_ch: tokio::sync::mpsc::Sender<admin_types::ReplicationMRF>, ctx: Ctx) {
    // defer xioutil.SafeClose(mrfCh): dropped at task end
    for (version_id, entry) in mrf_rec.entries.iter().filter(|(_, entry)| bucket.is_empty() || entry.bucket == bucket) {
        let report = admin_types::ReplicationMRF {
            node_name: node_name.clone(),
            object: entry.object.clone(),
            version_id: version_id.clone(),
            bucket: entry.bucket.clone(),
            retry_count: entry.retry_count,
            ..Default::default()
        };
        if !send_unless_canceled(&mrf_ch, report, &ctx).await {
            return;
        }
    }
}

/// A versioned marker lookup returns its metadata with a 405. Only accept that error with a real, matching marker identity.
pub(super) fn is_valid_marker(error: Option<&Error>, object_info: &ObjectInfo, version_id: &str, entry: &MRFReplicateEntry) -> bool {
    error.is_some_and(is_err_method_not_allowed) && object_info.delete_marker &&
        !version_id.is_empty() && object_info.version_id == version_id && !t_is_zero(&object_info.mod_time) &&
        object_info.bucket == entry.bucket && !object_info.name.is_empty() && object_info.name == decode_dir_object(&entry.object)
}

/// withILMExpiryReplication makes `DeleteObject` decide, under the object lock, whether the expiry delete of
/// `object` replicates (delete marker or purge of the addressed version).
pub fn with_ilm_expiry_replication_in(app: &'static AppState, ctx: &Ctx, options: &mut ObjectOptions, bucket: &str, object: &str) {
    let (ctx, bucket, object, opts_c) = (ctx.clone(), bucket.to_string(), object.to_string(), options.clone());
    options.set_eval_metadata_fn(Arc::new(move |oi: ObjectInfo, gerr: Option<Error>| -> futures::future::BoxFuture<'static, (ObjectInfo, ReplicateDecision, Option<Error>)> {
        let (ctx, bucket, object, opts_c) = (ctx.clone(), bucket.clone(), object.clone(), opts_c.clone());
        Box::pin(async move {
            let target = ObjectToDelete {
                object_v: ObjectV { object_name: object, version_id: opts_c.version_id.clone() },
                ..Default::default()
            };
            let dsc = check_replicate_delete(app, &ctx, &DeleteCheck { bucket: &bucket, request: &target, version: &oi, options: &opts_c, lookup_error: gerr.as_ref() }).await;
            (oi, dsc, None)
        })
    }));
}

/// ilmExpiryReplicationTask is the replication task of an expiry delete, or None when the delete is not pending
/// replication (no rule, a replication request, or the decision was negative).
pub fn ilm_expiry_replication_task(bucket: &str, object: &str, dobj: &ObjectInfo) -> Option<DeletedObjectReplicationInfo> {
    if dobj.replication_status != *replication::PENDING && dobj.version_purge_status != *replication::VERSION_PURGE_PENDING {
        return None;
    }
    let is_marker = dobj.delete_marker && dobj.version_purge_status.empty();
    let (marker, version) = if is_marker { (dobj.version_id.clone(), String::new()) } else { (String::new(), dobj.version_id.clone()) };
    Some(DeletedObjectReplicationInfo {
        deleted_object: DeletedObject {
            object_name: object.to_string(),
            version_id: version,
            delete_marker_version_id: marker,
            delete_marker_m_time: DeleteMarkerMTime { time: Some(dobj.mod_time.clone()) },
            delete_marker: dobj.delete_marker,
            replication_state: dobj.replication_state(),
            ..Default::default()
        },
        bucket: bucket.to_string(),
        event_type: REPLICATE_ILM_DELETE.to_string(),
        ..Default::default()
    })
}

/// scheduleILMExpiryReplication queues the replicated delete of an expiry that `DeleteObject` marked pending.
pub fn schedule_ilm_expiry_replication_task(app: &'static AppState, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>, source: &ObjectInfo, dobj: &ObjectInfo) {
    if let Some(task) = ilm_expiry_replication_task(&source.bucket, &source.name, dobj) {
        schedule_replication_delete(&app.repl, ctx, task, obj_api);
    }
}
