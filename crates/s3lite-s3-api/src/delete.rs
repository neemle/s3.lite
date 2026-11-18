//! DeleteObject, step by step like the old `DeleteObjectHandler`: replication trust and the authorization it selects, the
//! options (versioning, force delete, If-Match), the callbacks the object layer evaluates under its lock (replication
//! decision, retention and governance bypass, tier sweeper), the delete itself, then the event, the replication of the
//! delete and the sweep of the tiered copy.
use http::HeaderMap;
use crate::ctx::Cx;
use crate::delete_scope::Scope;
use crate::errors::from_api;
use crate::read::access_event;
use crate::reply::Sink;
use anyhow::Error;
use s3lite_ports::cmd::object_api_interface::{CheckPreconditionFn, ObjectOptions};
use s3lite_services::cmd::{ AppState, ConfigState, ObjRef,
    apply_replication_trust, authorize_replication_delete_with, authorize_request_with, canonicalize_e_tag, check_bucket_delete_metadata,
    del_opts, delete_object_action, evaluate_replication_trust, get_decrypted_e_tag, has_replication_request_headers, new_obj_sweeper,
    ObjSweeper, schedule_replication_delete, DeleteMarkerMTime, send_event_to, to_api_error, AuthCtx, DeletedObject, DeletedObjectReplicationInfo,
    ObjectToDelete, ObjectV, REPLICATE_INCOMING_DELETE,
};
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::config::dns;
use s3lite_services::internal::{event, http as xhttp, logger};
use s3lite_services::pkg::policy;
use s3lite_types::cmd::{is_err_bucket_not_found, is_err_object_not_found, is_err_version_not_found, ObjectInfo};
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::reloc::api_errors::{ERR_NONE, ERR_REPLICATION_PERMISSION_CHECK_ERROR};
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use s3s::dto::{DeleteObjectInput, DeleteObjectOutput};
use s3s::{S3Request, S3Response, S3Result};
use std::sync::{Arc, Mutex, PoisonError};

/// The sweeper of the tiered copy of the version that is deleted; the object layer's callbacks fill in what the stored
/// version is transitioned to.
pub(crate) type Sweeper = Arc<Mutex<ObjSweeper>>;

pub(crate) async fn delete_object(req: S3Request<DeleteObjectInput>) -> S3Result<S3Response<DeleteObjectOutput>> {
    let i = &req.input;
    let (cx, replica) = admit(&req, &i.bucket, &i.key).await?;
    refuse_dns_failure(&cx, &i.bucket).await?;
    refuse_force_delete_on_lock(&cx, &i.bucket).await?;
    let mut opts = del_opts(&cx.state.buckets, &cx.ctx, &cx.head, &i.bucket, &i.key).await.map_err(|e| cx.fail(&e))?;
    install_if_match(&mut opts, (cx.state, &cx.head.headers));
    let sweeper = new_sweeper(&i.bucket, &i.key, &opts);
    let scope = Scope::new(&cx, &i.bucket, &i.key);
    opts.set_eval_metadata_fn(scope.metadata_fn(&opts, replica, sweeper.clone()));
    let (_, locks) = check_bucket_delete_metadata(&cx.state.buckets, &i.bucket).await.map_err(|e| cx.fail(&e))?;
    let vid = apply_replica(&mut opts, replica);
    scope.guard_retention(&mut opts, &vid, locks.lock_enabled);
    let outcome = cx.objects.delete_object(&cx.ctx, &i.bucket, &i.key, opts.clone()).await;
    finish(&Run { cx: &cx, bucket: &i.bucket, key: &i.key }, outcome, &opts, sweeper).await
}

struct Run<'a> {
    cx: &'a Cx,
    bucket: &'a str,
    key: &'a str,
}

/// Trust of the replication markers, the authorization they select, the probe refusal and the trust applied to the
/// context and the request. True for a trusted replica.
async fn admit<T>(req: &S3Request<T>, bucket: &str, key: &str) -> S3Result<(Cx, bool)> {
    let mut cx = Cx::of("DeleteObject", req, bucket, key)?;
    let (trusted, replica, err) = evaluate_replication_trust(&cx.auth(), &cx.ctx, &cx.head, ObjRef { bucket, object: key }, policy::REPLICATE_DELETE_ACTION).await;
    if err != ERR_NONE {
        return Err(cx.deny(err));
    }
    authorize(&cx, trusted).await?;
    if cx.head.headers.contains_key(xhttp::SRV_SOURCE_REPLICATION_CHECK) {
        // requests to just validate replication settings and permissions are not allowed to delete data
        return Err(cx.deny(ERR_REPLICATION_PERMISSION_CHECK_ERROR));
    }
    if has_replication_request_headers(&cx.head.headers) {
        let (ctx, head) = apply_replication_trust(&cx.ctx, &cx.head, trusted, replica);
        cx.ctx = ctx;
        cx.head = Arc::new(head);
    }
    Ok((cx, replica))
}

/// A trusted replication delete needs DeleteObject and ReplicateDelete, any other one the (versioned) delete action.
async fn authorize(cx: &Cx, trusted: bool) -> S3Result<()> {
    let auth = AuthCtx::of(cx.state);
    let code = if trusted {
        authorize_replication_delete_with(&auth, &cx.ctx, &cx.head).await
    } else {
        let version = logger::get_req_info(&cx.ctx).map(|info| info.version_id.get()).unwrap_or_default();
        authorize_request_with(&auth, &cx.ctx, &cx.head, delete_object_action(&version)).await
    };
    if code == ERR_NONE { Ok(()) } else { Err(cx.deny(code)) }
}

/// With bucket federation the bucket must resolve in DNS (a store without the lookup answers NotImplemented: fine).
async fn refuse_dns_failure(cx: &Cx, bucket: &str) -> S3Result<()> {
    let Some(config) = cx.state.cfg.dns_config.as_ref() else { return Ok(()) };
    match config.get_value(bucket).await {
        Err(err) if !s3lite_errkit::has(&err, &dns::DnsError::NotImplemented) => Err(cx.fail(&err)),
        _ => Ok(()),
    }
}

/// Checked before `delOpts` reads the bucket versioning: unavailable bucket metadata must fail the request before a
/// force delete can reach the object layer.
async fn refuse_force_delete_on_lock(cx: &Cx, bucket: &str) -> S3Result<()> {
    let wanted = cx.head.value(xhttp::SRV_FORCE_DELETE);
    if !s3lite_kernel::domain::kernel::parse::parse_bool(&wanted).unwrap_or(false) {
        return Ok(());
    }
    let locks = cx.state.buckets.bucket_object_lock_sys.get_value(bucket).await.map_err(|e| cx.fail(&e))?;
    if !locks.lock_enabled {
        return Ok(());
    }
    let mut api = to_api_error(&cx.ctx, &Error::new(RequestError::InvalidArgument));
    api.description = "force-delete is forbidden on Object Locking enabled buckets".to_string();
    Err(from_api(api))
}

/// If-Match conditional delete: the object layer evaluates the callback against the version that will be removed while it
/// holds the delete lock, so the object cannot change between the ETag check and the delete.
fn install_if_match(opts: &mut ObjectOptions, (state, header): (&'static AppState, &HeaderMap)) {
    let wanted = xhttp::hdr::get(header, xhttp::IF_MATCH);
    if wanted.is_empty() {
        return;
    }
    opts.has_if_match = true;
    let header = header.clone();
    let check: CheckPreconditionFn = Arc::new(move |oi: ObjectInfo| {
        let (header, wanted) = (header.clone(), wanted.clone());
        Box::pin(async move { if_match_failed(&state.cfg, &header, &wanted, &oi).await })
    });
    opts.check_precond_fn = Some(check);
}

/// A delete marker has no ETag to match, `*` needs a live object, a concrete ETag is compared with the public one (derived
/// from the stored suffix for SSE-C/KMS objects, so a satisfiable condition is never refused for a missing key).
pub(crate) async fn if_match_failed(cfg: &'static ConfigState, header: &HeaderMap, wanted: &str, oi: &ObjectInfo) -> bool {
    if oi.delete_marker {
        return true;
    }
    if wanted.trim() == "*" {
        return false;
    }
    canonicalize_e_tag(&get_decrypted_e_tag(cfg, header, oi, false).await) != canonicalize_e_tag(wanted)
}

fn new_sweeper(bucket: &str, key: &str, opts: &ObjectOptions) -> Sweeper {
    let mut sweeper = new_obj_sweeper(bucket, key);
    sweeper.with_version(&opts.version_id).with_versioning(opts.versioned, opts.version_suspended);
    Arc::new(Mutex::new(sweeper))
}

/// A replicated delete is marked as a replica on the target; a replicated marker does not name a version this site has,
/// so the retention check addresses the unversioned key. Returns the version the retention check applies to.
fn apply_replica(opts: &mut ObjectOptions, replica: bool) -> String {
    let mut vid = opts.version_id.clone();
    if replica {
        opts.set_replica_status(replication::REPLICA.clone());
        if opts.delete_marker && opts.version_purge_status().empty() {
            // opts.VersionID names the delete marker to replicate, not yet present here: it must not replace a stored
            // version this site protects.
            vid = String::new();
            opts.refuse_locked_overwrite = true;
        }
    }
    vid
}

/// The reply and the follow-ups of the object layer's answer.
async fn finish(run: &Run<'_>, outcome: anyhow::Result<ObjectInfo>, opts: &ObjectOptions, sweeper: Sweeper) -> S3Result<S3Response<DeleteObjectOutput>> {
    let oi = match outcome {
        Ok(oi) => oi,
        Err(err) => return missing(run, &err, opts).await,
    };
    if oi.name.is_empty() {
        return Ok(S3Response::new(DeleteObjectOutput::default()));
    }
    announce(run, &oi).await;
    schedule_replication(run, &oi);
    sweep(run.cx, &sweeper);
    Ok(S3Response::new(deleted_output(&oi)))
}

/// A key or version that is not there is a success (an event tells it), unless the delete was conditional.
async fn missing(run: &Run<'_>, err: &Error, opts: &ObjectOptions) -> S3Result<S3Response<DeleteObjectOutput>> {
    let absent = is_err_object_not_found(err) || is_err_version_not_found(err);
    if is_err_bucket_not_found(err) || !absent || opts.has_if_match {
        // A conditional delete cannot satisfy its precondition against a missing object.
        return Err(run.cx.fail(err));
    }
    let oi = ObjectInfo { name: run.key.to_string(), version_id: opts.version_id.clone(), ..Default::default() };
    let mut sink = Sink::default();
    let args = access_event(run.cx, run.bucket, event::OBJECT_REMOVED_NO_OP, (&oi, &mut sink.headers)).await;
    send_event_to(run.cx.state, args);
    Ok(S3Response::new(DeleteObjectOutput::default()))
}

/// The version id of the delete (a delete marker is named in both headers); the null version is not announced.
fn deleted_output(oi: &ObjectInfo) -> DeleteObjectOutput {
    let named = !oi.version_id.is_empty() && oi.version_id != NULL_VERSION_ID;
    DeleteObjectOutput {
        version_id: named.then(|| oi.version_id.clone()),
        delete_marker: (named && oi.delete_marker).then_some(true),
        ..Default::default()
    }
}

/// ObjectRemoved:Delete, or ObjectRemoved:DeleteMarkerCreated when the delete created a marker.
async fn announce(run: &Run<'_>, oi: &ObjectInfo) {
    let name = if oi.delete_marker { event::OBJECT_REMOVED_DELETE_MARKER_CREATED } else { event::OBJECT_REMOVED_DELETE };
    let mut sink = Sink::default();
    send_event_to(run.cx.state, access_event(run.cx, run.bucket, name, (oi, &mut sink.headers)).await);
}

/// A delete (marker) or version purge that the replication rules selected is queued for the targets.
fn schedule_replication(run: &Run<'_>, oi: &ObjectInfo) {
    if oi.replication_status != *replication::PENDING && oi.version_purge_status != *replication::VERSION_PURGE_PENDING {
        return;
    }
    let (state, cx) = (run.cx.state, run.cx);
    let marker = oi.delete_marker && oi.version_purge_status.empty();
    let (marker_version, version) = if marker { (oi.version_id.clone(), String::new()) } else { (String::new(), oi.version_id.clone()) };
    let deleted = DeletedObject {
        object_name: run.key.to_string(),
        version_id: version,
        delete_marker_version_id: marker_version,
        delete_marker_m_time: DeleteMarkerMTime { time: Some(oi.mod_time) },
        replication_state: oi.replication_state(),
        delete_marker: oi.delete_marker,
        ..Default::default()
    };
    let info = DeletedObjectReplicationInfo {
        deleted_object: deleted,
        bucket: run.bucket.to_string(),
        event_type: REPLICATE_INCOMING_DELETE.to_string(),
        ..Default::default()
    };
    schedule_replication_delete(&state.repl, &cx.ctx, info, cx.objects.clone());
}

/// Removes the tiered object of the version that was overwritten by the delete.
fn sweep(cx: &Cx, sweeper: &Sweeper) {
    if !cx.state.tiers.tier_config_mgr.empty() {
        sweeper.lock().unwrap_or_else(PoisonError::into_inner).sweep(&cx.state.ilm);
    }
}

/// The delete target the callbacks of the object layer check (`ObjectToDelete` of a key and version).
pub(crate) fn target(key: &str, version: &str) -> ObjectToDelete {
    ObjectToDelete { object_v: ObjectV { object_name: key.to_string(), version_id: version.to_string() }, ..Default::default() }
}
