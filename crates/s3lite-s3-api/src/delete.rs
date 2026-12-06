//! DeleteObject, step by step like the old `DeleteObjectHandler`: replication trust and the authorization it selects, the
//! options (versioning, force delete, If-Match), the callbacks the object layer evaluates under its lock (replication
//! decision, retention and governance bypass, tier sweeper), the delete itself, then the event, the replication of the
//! delete and the sweep of the tiered copy.
use s3lite_services::cmd::HostPorts;
use http::HeaderMap;
use crate::ctx::Cx;
use crate::delete_scope::Scope;
use crate::errors::from_api;
use crate::read::access_event;
use crate::reply::Sink;
use anyhow::Error;
use s3lite_ports::cmd::object_api_interface::{CheckPreconditionFn, ObjectOptions};
use s3lite_services::cmd::{ AppState, ObjRef,
    apply_replication_trust, authorize_replication_delete_with, authorize_request_with, canonicalize_e_tag, check_bucket_delete_metadata,
    del_opts, delete_object_action, evaluate_replication_trust, get_decrypted_e_tag, has_replication_request_headers, new_obj_sweeper,
    ObjSweeper, schedule_replication_delete, DeleteMarkerMTime, send_event_to, to_api_error, AuthCtx, DeletedObject, DeletedObjectReplicationInfo,
    ObjectToDelete, ObjectV, REPLICATE_INCOMING_DELETE,
};
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::config::dns;
use s3lite_services::internal::{event, http as xhttp};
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

#[cfg(test)]
mod null_marker_tests;

pub(crate) async fn delete_object(request: S3Request<DeleteObjectInput>) -> S3Result<S3Response<DeleteObjectOutput>> {
    let i = &request.input;
    let (context, replica) = admit(&request, &i.bucket, &i.key).await?;
    refuse_dns_failure(&context, &i.bucket).await?;
    refuse_force_delete_on_lock(&context, &i.bucket).await?;
    let mut options = del_opts(&context.state.buckets, &context.ctx, &context.head, &i.bucket, &i.key).await.map_err(|error| context.fail(&error))?;
    install_if_match(&mut options, (context.state, &context.head.headers));
    let sweeper = new_sweeper(&i.bucket, &i.key, &options);
    let scope = Scope::new(&context, &i.bucket, &i.key);
    options.set_eval_metadata_fn(scope.metadata_fn(&options, replica, sweeper.clone()));
    let (_, locks) = check_bucket_delete_metadata(&context.state.buckets, &i.bucket).await.map_err(|error| context.fail(&error))?;
    let version_id = apply_replica(&mut options, replica);
    scope.guard_retention(&mut options, &version_id, locks.lock_enabled);
    let outcome = context.objects.delete_object(&context.ctx, &i.bucket, &i.key, options.clone()).await;
    finish(&Run { cx: &context, bucket: &i.bucket, key: &i.key }, outcome, &options, sweeper).await
}

struct Run<'a> {
    cx: &'a Cx,
    bucket: &'a str,
    key: &'a str,
}

/// Trust of the replication markers, the authorization they select, the probe refusal and the trust applied to the
/// context and the request. True for a trusted replica.
async fn admit<T>(request: &S3Request<T>, bucket: &str, key: &str) -> S3Result<(Cx, bool)> {
    let mut context = Cx::of(request);
    let (trusted, replica, error) = evaluate_replication_trust(&context.auth(), &context.ctx, &context.head, ObjRef { bucket, object: key }, policy::REPLICATE_DELETE_ACTION).await;
    if error != ERR_NONE {
        return Err(context.deny(error));
    }
    authorize(&context, trusted).await?;
    if context.head.headers.contains_key(xhttp::SRV_SOURCE_REPLICATION_CHECK.get()) {
        // requests to just validate replication settings and permissions are not allowed to delete data
        return Err(context.deny(ERR_REPLICATION_PERMISSION_CHECK_ERROR));
    }
    if has_replication_request_headers(&context.head.headers) {
        let (ctx, head) = apply_replication_trust(&context.ctx, &context.head, trusted, replica);
        context.ctx = ctx;
        context.head = Arc::new(head);
    }
    Ok((context, replica))
}

/// A trusted replication delete needs DeleteObject and ReplicateDelete, any other one the (versioned) delete action.
async fn authorize(context: &Cx, trusted: bool) -> S3Result<()> {
    let auth = AuthCtx::of(context.state);
    let code = if trusted {
        authorize_replication_delete_with(&auth, &context.ctx, &context.head).await
    } else {
        let version = context.info().version_id.get();
        authorize_request_with(&auth, &context.ctx, &context.head, delete_object_action(&version)).await
    };
    if code == ERR_NONE { Ok(()) } else { Err(context.deny(code)) }
}

/// With bucket federation the bucket must resolve in DNS (a store without the lookup answers NotImplemented: fine).
async fn refuse_dns_failure(context: &Cx, bucket: &str) -> S3Result<()> {
    let Some(config) = context.host.dns.as_ref() else { return Ok(()) };
    match config.get_value(bucket).await {
        Err(error) if !s3lite_errkit::has(&error, &dns::DnsError::NotImplemented) => Err(context.fail(&error)),
        _ => Ok(()),
    }
}

/// Checked before `delOpts` reads the bucket versioning: unavailable bucket metadata must fail the request before a
/// force delete can reach the object layer.
async fn refuse_force_delete_on_lock(context: &Cx, bucket: &str) -> S3Result<()> {
    let wanted = context.head.value(xhttp::SRV_FORCE_DELETE.get());
    if !s3lite_kernel::domain::kernel::parse::parse_bool(&wanted).unwrap_or(false) {
        return Ok(());
    }
    let locks = context.state.buckets.bucket_object_lock_sys.get_value(bucket).await.map_err(|error| context.fail(&error))?;
    if !locks.lock_enabled {
        return Ok(());
    }
    let mut api = to_api_error(&context.ctx, &Error::new(RequestError::InvalidArgument));
    api.description = "force-delete is forbidden on Object Locking enabled buckets".to_string();
    Err(from_api(api))
}

/// If-Match conditional delete: the object layer evaluates the callback against the version that will be removed while it
/// holds the delete lock, so the object cannot change between the ETag check and the delete.
fn install_if_match(options: &mut ObjectOptions, (state, header): (&'static AppState, &HeaderMap)) {
    let wanted = xhttp::hdr::get(header, xhttp::IF_MATCH);
    if wanted.is_empty() {
        return;
    }
    options.has_if_match = true;
    let header = header.clone();
    let check: CheckPreconditionFn = Arc::new(move |oi: ObjectInfo| {
        let (header, wanted) = (header.clone(), wanted.clone());
        Box::pin(async move { if_match_failed(state.host_ports(), &header, &wanted, &oi).await })
    });
    options.check_precond_fn = Some(check);
}

/// A delete marker has no ETag to match, `*` needs a live object, a concrete ETag is compared with the public one (derived
/// from the stored suffix for SSE-C/KMS objects, so a satisfiable condition is never refused for a missing key).
pub(crate) async fn if_match_failed(config: HostPorts<'static>, header: &HeaderMap, wanted: &str, oi: &ObjectInfo) -> bool {
    if oi.delete_marker {
        return true;
    }
    if wanted.trim() == "*" {
        return false;
    }
    canonicalize_e_tag(&get_decrypted_e_tag(config, header, oi, false).await) != canonicalize_e_tag(wanted)
}

fn new_sweeper(bucket: &str, key: &str, options: &ObjectOptions) -> Sweeper {
    let mut sweeper = new_obj_sweeper(bucket, key);
    sweeper.with_version(&options.version_id).with_versioning(options.versioned, options.version_suspended);
    Arc::new(Mutex::new(sweeper))
}

/// A replicated delete is marked as a replica on the target; a replicated marker does not name a version this site has,
/// so the retention check addresses the unversioned key. Returns the version the retention check applies to.
fn apply_replica(options: &mut ObjectOptions, replica: bool) -> String {
    let mut vid = options.version_id.clone();
    if replica {
        options.set_replica_status(replication::REPLICA.clone());
        if options.delete_marker && options.version_purge_status().empty() {
            // opts.VersionID names the delete marker to replicate, not yet present here: it must not replace a stored
            // version this site protects.
            vid = String::new();
            options.refuse_locked_overwrite = true;
        }
    }
    vid
}

/// The reply and the follow-ups of the object layer's answer.
async fn finish(run: &Run<'_>, outcome: anyhow::Result<ObjectInfo>, options: &ObjectOptions, sweeper: Sweeper) -> S3Result<S3Response<DeleteObjectOutput>> {
    let oi = match outcome {
        Ok(oi) => oi,
        Err(error) => return missing(run, &error, options).await,
    };
    if oi.name.is_empty() {
        return Ok(S3Response::new(DeleteObjectOutput::default()));
    }
    announce(run, &oi, options).await;
    schedule_replication(run, &oi);
    sweep(run.cx, &sweeper);
    Ok(S3Response::new(deleted_output(&oi)))
}

/// A key or version that is not there is a success (an event tells it), unless the delete was conditional.
async fn missing(run: &Run<'_>, err: &Error, options: &ObjectOptions) -> S3Result<S3Response<DeleteObjectOutput>> {
    let absent = is_err_object_not_found(err) || is_err_version_not_found(err);
    if is_err_bucket_not_found(err) || !absent || options.has_if_match {
        // A conditional delete cannot satisfy its precondition against a missing object.
        return Err(run.cx.fail(err));
    }
    let oi = ObjectInfo { name: run.key.to_string(), version_id: options.version_id.clone(), ..Default::default() };
    let mut sink = Sink::default();
    let args = access_event(run.cx, run.bucket, event::OBJECT_REMOVED_NO_OP, (&oi, &mut sink.headers)).await;
    send_event_to(run.cx.state, args);
    Ok(S3Response::new(DeleteObjectOutput::default()))
}

/// Both headers identify a delete marker, including a null marker in a suspended bucket.
fn deleted_output(oi: &ObjectInfo) -> DeleteObjectOutput {
    let named = !oi.version_id.is_empty() && (oi.version_id != NULL_VERSION_ID || oi.delete_marker);
    DeleteObjectOutput {
        version_id: named.then(|| oi.version_id.clone()),
        delete_marker: (named && oi.delete_marker).then_some(true),
        ..Default::default()
    }
}

/// ObjectRemoved:Delete, or ObjectRemoved:DeleteMarkerCreated when the delete created a marker.
async fn announce(run: &Run<'_>, oi: &ObjectInfo, options: &ObjectOptions) {
    let creates_marker = options.version_id.is_empty()
        || (options.delete_marker && options.version_purge_status().empty());
    let name = if oi.delete_marker && creates_marker {
        event::OBJECT_REMOVED_DELETE_MARKER_CREATED
    } else {
        event::OBJECT_REMOVED_DELETE
    };
    let mut sink = Sink::default();
    send_event_to(run.cx.state, access_event(run.cx, run.bucket, name, (oi, &mut sink.headers)).await);
}

/// A delete (marker) or version purge that the replication rules selected is queued for the targets.
fn schedule_replication(run: &Run<'_>, oi: &ObjectInfo) {
    if oi.replication_status != *replication::PENDING && oi.version_purge_status != *replication::VERSION_PURGE_PENDING {
        return;
    }
    let (state, context) = (run.cx.state, run.cx);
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
    schedule_replication_delete(&state.repl, &context.ctx, info, context.objects.clone());
}

/// Removes the tiered object of the version that was overwritten by the delete.
fn sweep(context: &Cx, sweeper: &Sweeper) {
    if !context.state.tiers.tier_config_mgr.empty() {
        sweeper.lock().unwrap_or_else(PoisonError::into_inner).sweep(&context.state.ilm);
    }
}

/// The delete target the callbacks of the object layer check (`ObjectToDelete` of a key and version).
pub(crate) fn target(key: &str, version: &str) -> ObjectToDelete {
    ObjectToDelete { object_v: ObjectV { object_name: key.to_string(), version_id: version.to_string() }, ..Default::default() }
}

#[cfg(test)]
mod tests;
