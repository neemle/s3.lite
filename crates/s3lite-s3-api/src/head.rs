//! HeadObject, step by step like the old `headObjectHandler`: stat the object (a replication target may answer for a
//! missing one), authorize with the stored tags, apply the expiry rule, check the conditional headers, build the headers.
use s3lite_services::cmd::HostPorts;
use crate::convert::non_empty;
use crate::precond;
use crate::read::{put, sse_headers, Read};
use crate::reply::Sink;
use anyhow::Error;
use http::HeaderMap;
use s3lite_http::internal::http as xhttp;
use s3lite_services::cmd::{
    authorize_versioned_request_with_potential_tags, current_replication_stats, get_proxy_targets, HEAD_OBJECT_API, is_replica_trusted,
    LC_EVENT_SRC_S3_HEAD_OBJECT, proxy_head_to_replication_target, ProxyRequest, ProxyResult, send_event_to, decrypt_object_info,
};
use s3lite_services::internal::crypto::Type;
use s3lite_services::internal::{crypto, event};
use s3lite_services::pkg::policy;
use s3lite_types::cmd::{is_err_object_not_found, is_err_read_quorum, is_err_version_not_found, object_info_of_err, ObjectInfo};
use s3lite_types::reloc::api_errors::ERR_NONE;
use s3s::dto::{HeadObjectInput, HeadObjectOutput};
use s3s::{S3Error, S3Request, S3Response, S3Result};

pub(crate) async fn head_object(request: S3Request<HeadObjectInput>) -> S3Result<S3Response<HeadObjectOutput>> {
    let i = &request.input;
    let mut reader = Read::begin(&request, &i.bucket, &i.key).await?;
    reader.opts.fast_get_obj_info = true;
    let (mut object_info, error) = stat(&reader).await;
    let proxy = match &error {
        Some(error) if !object_info.delete_marker && retriable(error) => proxy_head(&reader, &mut object_info).await,
        _ => ProxyResult::default(),
    };
    authorize(&reader, &object_info, error.as_ref(), &proxy).await?;
    if !proxy.proxy {
        admit_local(&reader, &object_info, error.as_ref()).await?;
    }
    respond(reader, object_info).await
}

/// The object is missing (the error answer, with the delete-marker headers) or the expiry rule and the replication heal
/// queue apply: both are for the local copy only.
async fn admit_local(reader: &Read, oi: &ObjectInfo, err: Option<&Error>) -> S3Result<()> {
    if let Some(error) = err {
        return Err(refuse(reader, error, oi).await);
    }
    reader.expire_on_read(oi, LC_EVENT_SRC_S3_HEAD_OBJECT).await?;
    reader.queue_heal(oi).await;
    Ok(())
}

/// A missing object (or one that cannot be read) may live on a replication target.
fn retriable(error: &Error) -> bool {
    is_err_object_not_found(error) || is_err_version_not_found(error) || is_err_read_quorum(error)
}

/// The stored info; an object-layer error carries the info of a delete marker.
async fn stat(reader: &Read) -> (ObjectInfo, Option<Error>) {
    match reader.cx.objects.get_object_info(&reader.cx.ctx, &reader.bucket, &reader.key, reader.opts.clone()).await {
        Ok(oi) => (oi, None),
        Err(error) => (object_info_of_err(&error).unwrap_or_default(), Some(error)),
    }
}

/// Proxies the HEAD to a replication target when active-active replication is in place and the caller may read.
async fn proxy_head(reader: &Read, oi: &mut ObjectInfo) -> ProxyResult {
    let (state, context) = (reader.cx.state, &reader.cx);
    let targets = get_proxy_targets(state, &context.ctx, &reader.bucket, &reader.key, &reader.opts).await;
    let allowed = authorize_versioned_request_with_potential_tags(&context.auth(), &context.ctx, &context.head, (policy::GET_OBJECT_ACTION, &reader.opts.version_id)).await;
    if targets.empty() || allowed != ERR_NONE {
        return ProxyResult::default();
    }
    let stats = current_replication_stats(&state.repl);
    stats.inc_proxy(&reader.bucket, HEAD_OBJECT_API, false);
    let request = ProxyRequest { ctx: &context.ctx, bucket: &reader.bucket, object: &reader.key, options: &reader.opts, targets: &targets };
    let (found, proxy) = proxy_head_to_replication_target(&state.repl, &request, reader.rs.as_ref()).await;
    if proxy.proxy && proxy.err.is_none() {
        *oi = found;
    }
    if proxy.err.is_some() {
        stats.inc_proxy(&reader.bucket, HEAD_OBJECT_API, true);
    }
    proxy
}

/// Authorization with the tags of the stored object, or with every candidate tag set when the object could not be read.
async fn authorize(reader: &Read, oi: &ObjectInfo, err: Option<&Error>, proxy: &ProxyResult) -> S3Result<()> {
    let unread = err.is_some_and(|_| !proxy.proxy) || proxy.err.is_some();
    if unread && let Some(read_err) = proxy.err.as_deref().or(err) {
        reader.authorize_failed(None, read_err).await?;
    } else {
        reader.authorize_existing(&oi.user_tags).await?;
    }
    match &proxy.err {
        Some(proxy_err) => Err(reader.cx.fail(proxy_err)),
        None => Ok(()),
    }
}

/// The error answer for an object that is not there: the replication state of a delete marker travels in the headers.
async fn refuse(reader: &Read, err: &Error, oi: &ObjectInfo) -> S3Error {
    let mut extra = HeaderMap::new();
    if reader.opts.check_dm_replication_ready && replication_ready(reader).await {
        put(&mut extra, xhttp::SRV_TARGET_REPLICATION_READY, "true");
    }
    reader.marker_error(err, Some(oi), extra, true).await
}

/// A delete marker is ready to be replicated when the object (latest version) answers, or reports a deletion.
async fn replication_ready(reader: &Read) -> bool {
    let mut options = reader.opts.clone();
    options.version_id = String::new();
    match reader.cx.objects.get_object_info(&reader.cx.ctx, &reader.bucket, &reader.key, options).await {
        Ok(_) => true,
        Err(error) => !object_info_of_err(&error).unwrap_or_default().version_id.is_empty(),
    }
}

/// The success path: conditional headers, SSE and object headers, the status and the access event.
async fn respond(mut reader: Read, mut oi: ObjectInfo) -> S3Result<S3Response<HeadObjectOutput>> {
    reader.filter_lock(&mut oi).await;
    if let (_, Some(error)) = decrypt_object_info((HostPorts::of(reader.cx.state), &reader.cx.ctx), &mut oi, Some(&reader.cx.head)).await {
        return Err(reader.cx.fail(&error));
    }
    if let Some(verdict) = precond::verdict(&reader.cx, &oi, &reader.opts) {
        return Err(verdict);
    }
    let mut sink = Sink::default();
    sse_headers(&mut sink.headers, &reader.cx.head.headers, &oi);
    check_customer_key(&reader, &oi)?;
    reader.object_headers(&mut sink.headers, &oi).await?;
    if reader.rs.is_some() || reader.opts.part_number > 0 {
        sink.status = Some(::http::StatusCode::PARTIAL_CONTENT);
    }
    let args = reader.event_args(event::OBJECT_ACCESSED_HEAD, &oi, &mut sink.headers).await;
    send_event_to(reader.cx.state, args);
    Ok(reply(sink))
}

/// An SSE-C object is only described to a caller that holds its key (replication peers are trusted).
fn check_customer_key(reader: &Read, oi: &ObjectInfo) -> S3Result<()> {
    let context = &reader.cx;
    if !crypto::SSEC.is_encrypted(&oi.user_defined) || is_replica_trusted(&context.ctx) {
        return Ok(());
    }
    crypto::SSEC.unseal_object_key(&context.head.headers, &oi.user_defined, &reader.bucket, &reader.key).map_err(|error| context.fail(&error))?;
    Ok(())
}

fn reply(sink: Sink) -> S3Response<HeadObjectOutput> {
    let out = HeadObjectOutput {
        content_length: sink.get("Content-Length").parse().ok(),
        content_range: non_empty(&sink.get("Content-Range")),
        ..Default::default()
    };
    let mut response = S3Response::new(out);
    sink.apply(&mut response);
    response
}
