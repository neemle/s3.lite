//! HeadObject, step by step like the old `headObjectHandler`: stat the object (a replication target may answer for a
//! missing one), authorize with the stored tags, apply the expiry rule, check the conditional headers, build the headers.
use crate::convert::non_empty;
use crate::precond;
use crate::read::{put, sse_headers, Read};
use crate::reply::Sink;
use anyhow::Error;
use http::HeaderMap;
use s3lite_http::internal::http as xhttp;
use s3lite_services::cmd::{
    authorizeVersionedRequestWithPotentialTags, currentReplicationStats, getProxyTargets, headObjectAPI, isReplicaTrusted,
    lcEventSrc_s3HeadObject, proxyHeadToReplicationTarget, proxyResult, sendEventTo, DecryptObjectInfo,
};
use s3lite_services::internal::crypto::Type;
use s3lite_services::internal::{crypto, event};
use s3lite_services::pkg::policy;
use s3lite_types::cmd::{isErrObjectNotFound, isErrReadQuorum, isErrVersionNotFound, objectInfoOfErr, ObjectInfo};
use s3lite_types::reloc::api_errors::ErrNone;
use s3s::dto::{HeadObjectInput, HeadObjectOutput};
use s3s::{S3Error, S3Request, S3Response, S3Result};

pub(crate) async fn head_object(req: S3Request<HeadObjectInput>) -> S3Result<S3Response<HeadObjectOutput>> {
    let i = &req.input;
    let mut rd = Read::begin("HeadObject", &req, &i.bucket, &i.key).await?;
    rd.opts.FastGetObjInfo = true;
    let (mut oi, err) = stat(&rd).await;
    let proxy = match &err {
        Some(e) if !oi.DeleteMarker && retriable(e) => proxy_head(&rd, &mut oi).await,
        _ => proxyResult::default(),
    };
    authorize(&rd, &oi, err.as_ref(), &proxy).await?;
    if !proxy.Proxy {
        admit_local(&rd, &oi, err.as_ref()).await?;
    }
    respond(rd, oi).await
}

/// The object is missing (the error answer, with the delete-marker headers) or the expiry rule and the replication heal
/// queue apply: both are for the local copy only.
async fn admit_local(rd: &Read, oi: &ObjectInfo, err: Option<&Error>) -> S3Result<()> {
    if let Some(e) = err {
        return Err(refuse(rd, e, oi).await);
    }
    rd.expire_on_read(oi, lcEventSrc_s3HeadObject).await?;
    rd.queue_heal(oi).await;
    Ok(())
}

/// A missing object (or one that cannot be read) may live on a replication target.
fn retriable(e: &Error) -> bool {
    isErrObjectNotFound(e) || isErrVersionNotFound(e) || isErrReadQuorum(e)
}

/// The stored info; an object-layer error carries the info of a delete marker.
async fn stat(rd: &Read) -> (ObjectInfo, Option<Error>) {
    match rd.cx.objects.GetObjectInfo(&rd.cx.ctx, &rd.bucket, &rd.key, rd.opts.clone()).await {
        Ok(oi) => (oi, None),
        Err(e) => (objectInfoOfErr(&e).unwrap_or_default(), Some(e)),
    }
}

/// Proxies the HEAD to a replication target when active-active replication is in place and the caller may read.
async fn proxy_head(rd: &Read, oi: &mut ObjectInfo) -> proxyResult {
    let (state, cx) = (rd.cx.state, &rd.cx);
    let targets = getProxyTargets(state, &cx.ctx, &rd.bucket, &rd.key, &rd.opts).await;
    let allowed = authorizeVersionedRequestWithPotentialTags(&cx.auth(), &cx.ctx, &cx.head, (policy::GetObjectAction, &rd.opts.VersionID)).await;
    if targets.Empty() || allowed != ErrNone {
        return proxyResult::default();
    }
    let stats = currentReplicationStats(&state.repl);
    stats.incProxy(&rd.bucket, headObjectAPI, false);
    let (found, proxy) = proxyHeadToReplicationTarget(&state.repl, &cx.ctx, &rd.bucket, &rd.key, rd.rs.as_ref(), &rd.opts, &targets).await;
    if proxy.Proxy && proxy.Err.is_none() {
        *oi = found;
    }
    if proxy.Err.is_some() {
        stats.incProxy(&rd.bucket, headObjectAPI, true);
    }
    proxy
}

/// Authorization with the tags of the stored object, or with every candidate tag set when the object could not be read.
async fn authorize(rd: &Read, oi: &ObjectInfo, err: Option<&Error>, proxy: &proxyResult) -> S3Result<()> {
    let unread = err.is_some_and(|_| !proxy.Proxy) || proxy.Err.is_some();
    if unread && let Some(read_err) = proxy.Err.as_deref().or(err) {
        rd.authorize_failed(None, read_err).await?;
    } else {
        rd.authorize_existing(&oi.UserTags).await?;
    }
    match &proxy.Err {
        Some(proxy_err) => Err(rd.cx.fail(proxy_err)),
        None => Ok(()),
    }
}

/// The error answer for an object that is not there: the replication state of a delete marker travels in the headers.
async fn refuse(rd: &Read, err: &Error, oi: &ObjectInfo) -> S3Error {
    let mut extra = HeaderMap::new();
    if rd.opts.CheckDMReplicationReady && replication_ready(rd).await {
        put(&mut extra, xhttp::SrvTargetReplicationReady, "true");
    }
    rd.marker_error(err, Some(oi), extra, true).await
}

/// A delete marker is ready to be replicated when the object (latest version) answers, or reports a deletion.
async fn replication_ready(rd: &Read) -> bool {
    let mut opts = rd.opts.clone();
    opts.VersionID = String::new();
    match rd.cx.objects.GetObjectInfo(&rd.cx.ctx, &rd.bucket, &rd.key, opts).await {
        Ok(_) => true,
        Err(e) => !objectInfoOfErr(&e).unwrap_or_default().VersionID.is_empty(),
    }
}

/// The success path: conditional headers, SSE and object headers, the status and the access event.
async fn respond(mut rd: Read, mut oi: ObjectInfo) -> S3Result<S3Response<HeadObjectOutput>> {
    rd.filter_lock(&mut oi).await;
    if let (_, Some(err)) = DecryptObjectInfo((&rd.cx.state.cfg, &rd.cx.ctx), &mut oi, Some(&rd.cx.head)).await {
        return Err(rd.cx.fail(&err));
    }
    if let Some(verdict) = precond::verdict(&rd.cx, &oi, &rd.opts) {
        return Err(verdict);
    }
    let mut sink = Sink::default();
    sse_headers(&mut sink.headers, &rd.cx.head.headers, &oi);
    check_customer_key(&rd, &oi)?;
    rd.object_headers(&mut sink.headers, &oi).await?;
    if rd.rs.is_some() || rd.opts.PartNumber > 0 {
        sink.status = Some(::http::StatusCode::PARTIAL_CONTENT);
    }
    let args = rd.event_args(event::ObjectAccessedHead, &oi, &mut sink.headers).await;
    sendEventTo(rd.cx.state, args);
    Ok(reply(sink))
}

/// An SSE-C object is only described to a caller that holds its key (replication peers are trusted).
fn check_customer_key(rd: &Read, oi: &ObjectInfo) -> S3Result<()> {
    let cx = &rd.cx;
    if !crypto::SSEC.IsEncrypted(&oi.UserDefined) || isReplicaTrusted(&cx.ctx) {
        return Ok(());
    }
    crypto::SSEC.UnsealObjectKey(&cx.head.headers, &oi.UserDefined, &rd.bucket, &rd.key).map_err(|e| cx.fail(&e))?;
    Ok(())
}

fn reply(sink: Sink) -> S3Response<HeadObjectOutput> {
    let out = HeadObjectOutput {
        content_length: sink.get("Content-Length").parse().ok(),
        content_range: non_empty(&sink.get("Content-Range")),
        ..Default::default()
    };
    let mut resp = S3Response::new(out);
    sink.apply(&mut resp);
    resp
}
