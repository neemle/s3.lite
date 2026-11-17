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
    applyReplicationTrust, authorizeReplicationDeleteWith, authorizeRequestWith, canonicalizeETag, checkBucketDeleteMetadata,
    delOpts, deleteObjectAction, evaluateReplicationTrust, getDecryptedETag, hasReplicationRequestHeaders, newObjSweeper,
    objSweeper, scheduleReplicationDelete, DeleteMarkerMTime, sendEventTo, toAPIError, AuthCtx, DeletedObject, DeletedObjectReplicationInfo,
    ObjectToDelete, ObjectV, ReplicateIncomingDelete,
};
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::config::dns;
use s3lite_services::internal::{event, http as xhttp, logger};
use s3lite_services::pkg::policy;
use s3lite_types::cmd::{isErrBucketNotFound, isErrObjectNotFound, isErrVersionNotFound, ObjectInfo};
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::reloc::api_errors::{ErrNone, ErrReplicationPermissionCheckError};
use s3lite_types::reloc::xl_consts::nullVersionID;
use s3s::dto::{DeleteObjectInput, DeleteObjectOutput};
use s3s::{S3Request, S3Response, S3Result};
use std::sync::{Arc, Mutex, PoisonError};

/// The sweeper of the tiered copy of the version that is deleted; the object layer's callbacks fill in what the stored
/// version is transitioned to.
pub(crate) type Sweeper = Arc<Mutex<objSweeper>>;

pub(crate) async fn delete_object(req: S3Request<DeleteObjectInput>) -> S3Result<S3Response<DeleteObjectOutput>> {
    let i = &req.input;
    let (cx, replica) = admit(&req, &i.bucket, &i.key).await?;
    refuse_dns_failure(&cx, &i.bucket).await?;
    refuse_force_delete_on_lock(&cx, &i.bucket).await?;
    let mut opts = delOpts(&cx.state.buckets, &cx.ctx, &cx.head, &i.bucket, &i.key).await.map_err(|e| cx.fail(&e))?;
    install_if_match(&mut opts, (cx.state, &cx.head.headers));
    let sweeper = new_sweeper(&i.bucket, &i.key, &opts);
    let scope = Scope::new(&cx, &i.bucket, &i.key);
    opts.SetEvalMetadataFn(scope.metadata_fn(&opts, replica, sweeper.clone()));
    let (_, locks) = checkBucketDeleteMetadata(&cx.state.buckets, &i.bucket).await.map_err(|e| cx.fail(&e))?;
    let vid = apply_replica(&mut opts, replica);
    scope.guard_retention(&mut opts, &vid, locks.LockEnabled);
    let outcome = cx.objects.DeleteObject(&cx.ctx, &i.bucket, &i.key, opts.clone()).await;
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
    let (trusted, replica, err) = evaluateReplicationTrust(&cx.auth(), &cx.ctx, &cx.head, ObjRef { bucket, object: key }, policy::ReplicateDeleteAction).await;
    if err != ErrNone {
        return Err(cx.deny(err));
    }
    authorize(&cx, trusted).await?;
    if cx.head.headers.contains_key(xhttp::SrvSourceReplicationCheck) {
        // requests to just validate replication settings and permissions are not allowed to delete data
        return Err(cx.deny(ErrReplicationPermissionCheckError));
    }
    if hasReplicationRequestHeaders(&cx.head.headers) {
        let (ctx, head) = applyReplicationTrust(&cx.ctx, &cx.head, trusted, replica);
        cx.ctx = ctx;
        cx.head = Arc::new(head);
    }
    Ok((cx, replica))
}

/// A trusted replication delete needs DeleteObject and ReplicateDelete, any other one the (versioned) delete action.
async fn authorize(cx: &Cx, trusted: bool) -> S3Result<()> {
    let auth = AuthCtx::of(cx.state);
    let code = if trusted {
        authorizeReplicationDeleteWith(&auth, &cx.ctx, &cx.head).await
    } else {
        let version = logger::GetReqInfo(&cx.ctx).map(|info| info.VersionID.get()).unwrap_or_default();
        authorizeRequestWith(&auth, &cx.ctx, &cx.head, deleteObjectAction(&version)).await
    };
    if code == ErrNone { Ok(()) } else { Err(cx.deny(code)) }
}

/// With bucket federation the bucket must resolve in DNS (a store without the lookup answers NotImplemented: fine).
async fn refuse_dns_failure(cx: &Cx, bucket: &str) -> S3Result<()> {
    let Some(config) = cx.state.cfg.dns_config.as_ref() else { return Ok(()) };
    match config.Get(bucket).await {
        Err(err) if !s3lite_errkit::has(&err, &dns::DnsError::NotImplemented) => Err(cx.fail(&err)),
        _ => Ok(()),
    }
}

/// Checked before `delOpts` reads the bucket versioning: unavailable bucket metadata must fail the request before a
/// force delete can reach the object layer.
async fn refuse_force_delete_on_lock(cx: &Cx, bucket: &str) -> S3Result<()> {
    let wanted = cx.head.value(xhttp::SrvForceDelete);
    if !s3lite_kernel::domain::kernel::parse::parse_bool(&wanted).unwrap_or(false) {
        return Ok(());
    }
    let locks = cx.state.buckets.bucket_object_lock_sys.Get(bucket).await.map_err(|e| cx.fail(&e))?;
    if !locks.LockEnabled {
        return Ok(());
    }
    let mut api = toAPIError(&cx.ctx, &Error::new(RequestError::InvalidArgument));
    api.Description = "force-delete is forbidden on Object Locking enabled buckets".to_string();
    Err(from_api(api))
}

/// If-Match conditional delete: the object layer evaluates the callback against the version that will be removed while it
/// holds the delete lock, so the object cannot change between the ETag check and the delete.
fn install_if_match(opts: &mut ObjectOptions, (state, header): (&'static AppState, &HeaderMap)) {
    let wanted = xhttp::hdr::get(header, xhttp::IfMatch);
    if wanted.is_empty() {
        return;
    }
    opts.HasIfMatch = true;
    let header = header.clone();
    let check: CheckPreconditionFn = Arc::new(move |oi: ObjectInfo| {
        let (header, wanted) = (header.clone(), wanted.clone());
        Box::pin(async move { if_match_failed(&state.cfg, &header, &wanted, &oi).await })
    });
    opts.CheckPrecondFn = Some(check);
}

/// A delete marker has no ETag to match, `*` needs a live object, a concrete ETag is compared with the public one (derived
/// from the stored suffix for SSE-C/KMS objects, so a satisfiable condition is never refused for a missing key).
pub(crate) async fn if_match_failed(cfg: &'static ConfigState, header: &HeaderMap, wanted: &str, oi: &ObjectInfo) -> bool {
    if oi.DeleteMarker {
        return true;
    }
    if wanted.trim() == "*" {
        return false;
    }
    canonicalizeETag(&getDecryptedETag(cfg, header, oi, false).await) != canonicalizeETag(wanted)
}

fn new_sweeper(bucket: &str, key: &str, opts: &ObjectOptions) -> Sweeper {
    let mut sweeper = newObjSweeper(bucket, key);
    sweeper.WithVersion(&opts.VersionID).WithVersioning(opts.Versioned, opts.VersionSuspended);
    Arc::new(Mutex::new(sweeper))
}

/// A replicated delete is marked as a replica on the target; a replicated marker does not name a version this site has,
/// so the retention check addresses the unversioned key. Returns the version the retention check applies to.
fn apply_replica(opts: &mut ObjectOptions, replica: bool) -> String {
    let mut vid = opts.VersionID.clone();
    if replica {
        opts.SetReplicaStatus(replication::Replica.clone());
        if opts.DeleteMarker && opts.VersionPurgeStatus().Empty() {
            // opts.VersionID names the delete marker to replicate, not yet present here: it must not replace a stored
            // version this site protects.
            vid = String::new();
            opts.RefuseLockedOverwrite = true;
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
    if oi.Name.is_empty() {
        return Ok(S3Response::new(DeleteObjectOutput::default()));
    }
    announce(run, &oi).await;
    schedule_replication(run, &oi);
    sweep(run.cx, &sweeper);
    Ok(S3Response::new(deleted_output(&oi)))
}

/// A key or version that is not there is a success (an event tells it), unless the delete was conditional.
async fn missing(run: &Run<'_>, err: &Error, opts: &ObjectOptions) -> S3Result<S3Response<DeleteObjectOutput>> {
    let absent = isErrObjectNotFound(err) || isErrVersionNotFound(err);
    if isErrBucketNotFound(err) || !absent || opts.HasIfMatch {
        // A conditional delete cannot satisfy its precondition against a missing object.
        return Err(run.cx.fail(err));
    }
    let oi = ObjectInfo { Name: run.key.to_string(), VersionID: opts.VersionID.clone(), ..Default::default() };
    let mut sink = Sink::default();
    let args = access_event(run.cx, run.bucket, event::ObjectRemovedNoOP, (&oi, &mut sink.headers)).await;
    sendEventTo(run.cx.state, args);
    Ok(S3Response::new(DeleteObjectOutput::default()))
}

/// The version id of the delete (a delete marker is named in both headers); the null version is not announced.
fn deleted_output(oi: &ObjectInfo) -> DeleteObjectOutput {
    let named = !oi.VersionID.is_empty() && oi.VersionID != nullVersionID;
    DeleteObjectOutput {
        version_id: named.then(|| oi.VersionID.clone()),
        delete_marker: (named && oi.DeleteMarker).then_some(true),
        ..Default::default()
    }
}

/// ObjectRemoved:Delete, or ObjectRemoved:DeleteMarkerCreated when the delete created a marker.
async fn announce(run: &Run<'_>, oi: &ObjectInfo) {
    let name = if oi.DeleteMarker { event::ObjectRemovedDeleteMarkerCreated } else { event::ObjectRemovedDelete };
    let mut sink = Sink::default();
    sendEventTo(run.cx.state, access_event(run.cx, run.bucket, name, (oi, &mut sink.headers)).await);
}

/// A delete (marker) or version purge that the replication rules selected is queued for the targets.
fn schedule_replication(run: &Run<'_>, oi: &ObjectInfo) {
    if oi.ReplicationStatus != *replication::Pending && oi.VersionPurgeStatus != *replication::VersionPurgePending {
        return;
    }
    let (state, cx) = (run.cx.state, run.cx);
    let marker = oi.DeleteMarker && oi.VersionPurgeStatus.Empty();
    let (marker_version, version) = if marker { (oi.VersionID.clone(), String::new()) } else { (String::new(), oi.VersionID.clone()) };
    let deleted = DeletedObject {
        ObjectName: run.key.to_string(),
        VersionID: version,
        DeleteMarkerVersionID: marker_version,
        DeleteMarkerMTime: DeleteMarkerMTime { Time: Some(oi.ModTime) },
        ReplicationState: oi.ReplicationState(),
        DeleteMarker: oi.DeleteMarker,
        ..Default::default()
    };
    let info = DeletedObjectReplicationInfo {
        DeletedObject: deleted,
        Bucket: run.bucket.to_string(),
        EventType: ReplicateIncomingDelete.to_string(),
        ..Default::default()
    };
    scheduleReplicationDelete(&state.repl, &cx.ctx, info, cx.objects.clone());
}

/// Removes the tiered object of the version that was overwritten by the delete.
fn sweep(cx: &Cx, sweeper: &Sweeper) {
    if !cx.state.tiers.tier_config_mgr.Empty() {
        sweeper.lock().unwrap_or_else(PoisonError::into_inner).Sweep(&cx.state.ilm);
    }
}

/// The delete target the callbacks of the object layer check (`ObjectToDelete` of a key and version).
pub(crate) fn target(key: &str, version: &str) -> ObjectToDelete {
    ObjectToDelete { ObjectV: ObjectV { ObjectName: key.to_string(), VersionID: version.to_string() }, ..Default::default() }
}
