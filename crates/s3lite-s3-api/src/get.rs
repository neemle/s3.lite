//! GetObject (and DeleteObject for now): the object is opened with the conditions of the request checked inside the
//! object layer (`CheckPrecondFn`), the failure and success paths follow the old `getObjectHandler` step by step, the
//! body streams from a task that owns the reader.
use crate::convert::non_empty;
use crate::ctx::Cx;
use crate::errors::from_err;
use crate::precond;
use crate::read::{sse_headers, Read};
use crate::reply::Sink;
use anyhow::Error;
use bytes::{Bytes, BytesMut};
use futures::{Stream, StreamExt};
use http::HeaderMap;
use s3lite_ports::cmd::object_api_interface::{CheckPreconditionFn, ObjectOptions};
use s3lite_ports::ports::object::{ObjectRef, ReadRequest};
use s3lite_services::cmd::{
    authorizeVersionedRequestWithExistingTags, authorizeVersionedRequestWithPotentialTags, currentReplicationStats,
    delOpts, eventArgs, getDecryptedETag, getObjectAPI, getProxyTargets, lcEventSrc_s3GetObject,
    proxyGetToReplicationTarget, proxyResult, replLogIf, sendEvent, DecryptObjectInfo, ErrorRespToObjectError,
};
use s3lite_services::internal::{crypto, event};
use s3lite_services::pkg::policy;
use s3lite_services::vendor::net_http as nh;
use s3lite_types::cmd::{
    isErrBucketNotFound, isErrInvalidRange, isErrObjectNotFound, isErrPreconditionFailed, isErrReadQuorum,
    isErrVersionNotFound, objectInfoOfErr, ObjectInfo,
};
use s3lite_types::reloc::api_errors::ErrNone;
use s3lite_types::reloc::readers::GetObjectReader;
use s3s::dto::{DeleteObjectInput, DeleteObjectOutput, GetObjectInput, GetObjectOutput, StreamingBlob};
use s3s::{S3Error, S3Request, S3Response, S3Result};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;

/// What the precondition callback of the object layer learned: the tags the stored object carries (once it was read
/// far enough) and the error that stopped the read (authorization, decryption, conditional headers).
#[derive(Default)]
struct Gate {
    tags: Mutex<Option<String>>,
    verdict: Mutex<Option<S3Error>>,
}

impl Gate {
    fn tags(&self) -> Option<String> {
        self.tags.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn take_verdict(&self) -> Option<S3Error> {
        self.verdict.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    fn set(&self, tags: String, verdict: Option<S3Error>) {
        *self.tags.lock().unwrap_or_else(PoisonError::into_inner) = Some(tags);
        *self.verdict.lock().unwrap_or_else(PoisonError::into_inner) = verdict;
    }
}

pub(crate) async fn get_object(req: S3Request<GetObjectInput>) -> S3Result<S3Response<GetObjectOutput>> {
    let i = &req.input;
    let mut rd = Read::begin("GetObject", &req, &i.bucket, &i.key).await?;
    let gate = Arc::new(Gate::default());
    rd.opts.CheckPrecondFn = Some(precondition_fn(&rd, gate.clone()));
    rd.opts.FastGetObjInfo = true;
    let (reader, proxied) = match open(&rd).await {
        Ok(gr) => (gr, false),
        Err(err) => recover(&rd, &gate, err).await?,
    };
    respond(rd, &gate, reader, proxied).await
}

async fn open(rd: &Read) -> anyhow::Result<GetObjectReader> {
    let request = ReadRequest { rs: rd.rs.clone(), h: rd.cx.shim.Header.clone() };
    let target = ObjectRef::new(&rd.bucket, &rd.key);
    rd.cx.objects.GetObjectNInfo(&rd.cx.ctx, target, request, rd.opts.clone()).await
}

/// The object layer calls this with the stored info before it opens the data; true stops the read, the gate keeps why.
fn precondition_fn(rd: &Read, gate: Arc<Gate>) -> CheckPreconditionFn {
    let (cx, opts) = (Cx { ctx: rd.cx.ctx.clone(), shim: rd.cx.shim.clone(), objects: rd.cx.objects.clone(), state: rd.cx.state }, rd.opts.clone());
    let cx = Arc::new(cx);
    Arc::new(move |oi: ObjectInfo| -> futures::future::BoxFuture<'static, bool> {
        let (cx, opts, gate) = (cx.clone(), opts.clone(), gate.clone());
        Box::pin(async move {
            let verdict = judge(&cx, &opts, oi.clone()).await;
            let stop = verdict.is_some();
            gate.set(oi.UserTags, verdict);
            stop
        })
    })
}

/// Authorization with the stored tags, decryption of the info and the conditional headers, in this order.
async fn judge(cx: &Cx, opts: &ObjectOptions, mut oi: ObjectInfo) -> Option<S3Error> {
    let code = authorizeVersionedRequestWithExistingTags(&cx.ctx, &cx.shim, policy::GetObjectAction, &opts.VersionID, &oi.UserTags).await;
    if code != ErrNone {
        return Some(cx.deny(code));
    }
    if let (_, Some(err)) = DecryptObjectInfo(&mut oi, Some(&cx.shim)).await {
        return Some(from_err(&cx.ctx, &err));
    }
    precond::verdict(&cx.shim.Header, &oi, opts)
}

/// A read that failed: replication may serve it from a target, else the error is the answer (after the authorization
/// that decides between the namespace error and AccessDenied).
async fn recover(rd: &Read, gate: &Gate, err: Error) -> S3Result<(GetObjectReader, bool)> {
    let info = objectInfoOfErr(&err);
    let marker = info.as_ref().is_some_and(|i| i.DeleteMarker);
    let mut proxy = proxyResult::default();
    if (isErrObjectNotFound(&err) || isErrVersionNotFound(&err) || isErrReadQuorum(&err)) && !marker {
        let (served, state) = proxy_get(rd).await;
        if let Some(reader) = served {
            return Ok((reader, true));
        }
        proxy = state;
    }
    Err(refuse(rd, gate, (&err, info.as_ref()), &proxy).await)
}

/// Proxies the read to a replication target when active-active replication is in place and the caller may read.
async fn proxy_get(rd: &Read) -> (Option<GetObjectReader>, proxyResult) {
    let (state, cx) = (rd.cx.state, &rd.cx);
    let targets = getProxyTargets(state, &cx.ctx, &rd.bucket, &rd.key, &rd.opts).await;
    let allowed = authorizeVersionedRequestWithPotentialTags(&cx.ctx, &cx.shim, policy::GetObjectAction, &rd.opts.VersionID).await;
    if targets.Empty() || allowed != ErrNone {
        return (None, proxyResult::default());
    }
    let stats = currentReplicationStats(&state.repl);
    stats.incProxy(&rd.bucket, getObjectAPI, false);
    let rs = rd.rs.as_ref();
    let (reader, proxy, failure) = proxyGetToReplicationTarget(&state.repl, &cx.ctx, &rd.bucket, &rd.key, rs, cx.shim.Header.clone(), rd.opts.clone(), &targets).await;
    let failed = failure.is_some();
    if let Some(failure) = failure {
        stats.incProxy(&rd.bucket, getObjectAPI, true);
        log_proxy_failure(rd, failure);
    }
    if !failed && proxy.Proxy {
        return (reader, proxy);
    }
    if let Some(mut unserved) = reader {
        let _ = unserved.Close();
    }
    (None, proxy)
}

fn log_proxy_failure(rd: &Read, failure: Error) {
    let text = failure.to_string();
    let err = ErrorRespToObjectError(failure, &[&rd.bucket, &rd.key]);
    let expected = isErrBucketNotFound(&err) || isErrObjectNotFound(&err) || isErrVersionNotFound(&err);
    if !(expected || isErrPreconditionFailed(&err) || isErrInvalidRange(&err)) {
        let msg = format!("Proxying request (replication) failed for {}/{}({}) - {}", rd.bucket, rd.key, rd.opts.VersionID, text);
        replLogIf(&rd.cx.ctx, Some(anyhow::anyhow!(msg)), &[]);
    }
}

/// The error answer of a read that failed and was not served by a proxy.
async fn refuse(rd: &Read, gate: &Gate, failed: (&Error, Option<&ObjectInfo>), proxy: &proxyResult) -> S3Error {
    // The precondition callback already decided (conditional header, authorization with the stored tags, decryption).
    if let Some(verdict) = gate.take_verdict() {
        return verdict;
    }
    let (err, info) = failed;
    let read_err: &Error = proxy.Err.as_deref().unwrap_or(err);
    if let Err(denied) = rd.authorize_failed(gate.tags().as_deref(), read_err).await {
        return denied;
    }
    if let Some(proxy_err) = &proxy.Err {
        return rd.cx.fail(proxy_err);
    }
    rd.marker_error(err, info, HeaderMap::new(), false).await
}

/// Closes the reader (and so releases the namespace lock it holds) unless the body task took it over.
struct Closing(Option<GetObjectReader>);

impl Closing {
    fn info(&self) -> ObjectInfo {
        self.0.as_ref().map(|g| g.ObjInfo.clone()).unwrap_or_default()
    }

    fn take(&mut self) -> Option<GetObjectReader> {
        self.0.take()
    }
}

impl Drop for Closing {
    fn drop(&mut self) {
        if let Some(mut gr) = self.0.take() {
            let _ = gr.Close();
        }
    }
}

/// The success path: expiry on read, headers of the object, the streamed body and the access event.
async fn respond(mut rd: Read, gate: &Gate, gr: GetObjectReader, proxied: bool) -> S3Result<S3Response<GetObjectOutput>> {
    let mut reader = Closing(Some(gr));
    let stored = reader.info();
    admit(&rd, gate, &stored, proxied).await?;
    let mut oi = stored;
    rd.filter_lock(&mut oi).await;
    let mut sink = Sink::default();
    encryption_headers(&rd, sink.writer(), &mut oi).await;
    rd.object_headers(sink.writer(), &oi).await?;
    let part_request = rd.rs.is_some() || rd.opts.PartNumber > 0;
    if part_request {
        sink.writer().WriteHeader(206);
    }
    let args = rd.event_args(event::ObjectAccessedGet, &oi, sink.writer()).await;
    let body = match reader.take() {
        Some(gr) => Some(open_body(&rd.cx, pump(gr, args)).await?),
        None => None,
    };
    Ok(reply(body, sink))
}

/// The checks of an opened object: authorization with its tags when the precondition callback did not see them, the
/// expiry rule and the replication heal queue (both only for the local copy).
async fn admit(rd: &Read, gate: &Gate, stored: &ObjectInfo, proxied: bool) -> S3Result<()> {
    if gate.tags().is_none() {
        rd.authorize_existing(&stored.UserTags).await?;
    }
    if !proxied {
        rd.expire_on_read(stored, lcEventSrc_s3GetObject).await?;
        rd.queue_heal(stored).await;
    }
    Ok(())
}

/// SSE response headers of an encrypted object; the stored ETag of an SSE-C/KMS object is replaced by the one S3 shows.
async fn encryption_headers(rd: &Read, w: &mut dyn nh::ResponseWriter, oi: &mut ObjectInfo) {
    let (_, encrypted) = crypto::IsEncrypted(&oi.UserDefined);
    if encrypted {
        sse_headers(w, &rd.cx.shim.Header, oi);
        oi.ETag = getDecryptedETag(&rd.cx.shim.Header, oi, false).await;
    }
}

/// The reply: the body and the headers the helpers collected (they carry the length and the range).
fn reply(body: Option<StreamingBlob>, sink: Sink) -> S3Response<GetObjectOutput> {
    let out = GetObjectOutput {
        body,
        content_length: sink.get("Content-Length").parse().ok(),
        content_range: non_empty(&sink.get("Content-Range")),
        ..Default::default()
    };
    let mut resp = S3Response::new(out);
    sink.apply(&mut resp);
    resp
}

/// Reads the object on its own task (the reader is not `Sync`, the stream of s3s must be) and closes it at the end,
/// which releases the namespace lock the reader holds. The access event goes out once the whole object was read.
fn pump(mut gr: GetObjectReader, args: eventArgs) -> mpsc::Receiver<Result<Bytes, std::io::Error>> {
    let (tx, rx) = mpsc::channel(4);
    tokio::spawn(async move {
        let finished = stream(&mut gr, &tx).await;
        let _ = gr.Close();
        if finished {
            sendEvent(args);
        }
    });
    rx
}

/// Copies the object into the channel; true when the object was read to its end.
async fn stream(gr: &mut GetObjectReader, tx: &mpsc::Sender<Result<Bytes, std::io::Error>>) -> bool {
    loop {
        let mut buf = BytesMut::with_capacity(64 * 1024);
        match gr.read_buf(&mut buf).await {
            Ok(0) => return true,
            Ok(_) if tx.send(Ok(buf.freeze())).await.is_ok() => {}
            Ok(_) => return false,
            Err(e) => {
                let _ = tx.send(Err(e)).await;
                return false;
            }
        }
    }
}

/// The body stream once the first block was read: the old handler wrote nothing before the first read succeeded, so a
/// read that fails right away (not enough shards left) is an error response, not a 200 that dies without a body.
async fn open_body(cx: &Cx, rx: mpsc::Receiver<Result<Bytes, std::io::Error>>) -> S3Result<StreamingBlob> {
    match after_first_block(rx).await {
        Ok(stream) => Ok(StreamingBlob::wrap(stream)),
        Err(e) => Err(cx.fail(&Error::from(e))),
    }
}

async fn after_first_block(
    mut rx: mpsc::Receiver<Result<Bytes, std::io::Error>>,
) -> Result<impl Stream<Item = Result<Bytes, std::io::Error>> + Send + Sync + 'static, std::io::Error> {
    let first = rx.recv().await.transpose()?;
    Ok(futures::stream::iter(first.map(Ok::<Bytes, std::io::Error>)).chain(PipeStream(rx)))
}

struct PipeStream(mpsc::Receiver<Result<Bytes, std::io::Error>>);

impl Stream for PipeStream {
    type Item = Result<Bytes, std::io::Error>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0.poll_recv(cx)
    }
}

pub(crate) async fn delete_object(req: S3Request<DeleteObjectInput>) -> S3Result<S3Response<DeleteObjectOutput>> {
    let i = &req.input;
    let cx = Cx::of("DeleteObject", &req, &i.bucket, &i.key)?;
    let opts: ObjectOptions = delOpts(&cx.state.buckets, &cx.ctx, &cx.shim, &i.bucket, &i.key).await.map_err(|e| cx.fail(&e))?;
    let oi = match cx.objects.DeleteObject(&cx.ctx, &i.bucket, &i.key, opts).await {
        Ok(oi) => oi,
        Err(e) if isErrObjectNotFound(&e) || isErrVersionNotFound(&e) => ObjectInfo::default(),
        Err(e) => return Err(cx.fail(&e)),
    };
    let out = DeleteObjectOutput {
        delete_marker: oi.DeleteMarker.then_some(true),
        version_id: non_empty(&oi.VersionID),
        ..Default::default()
    };
    Ok(S3Response::with_status(out, http::StatusCode::NO_CONTENT))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_read_that_fails_at_once_is_an_error() {
        let (tx, rx) = mpsc::channel(4);
        tx.send(Err(std::io::Error::other("insufficient read quorum"))).await.unwrap();
        assert!(after_first_block(rx).await.is_err());
    }

    #[tokio::test]
    async fn the_first_block_stays_in_front_of_the_rest() {
        let (tx, rx) = mpsc::channel(4);
        tx.send(Ok(Bytes::from_static(b"ab"))).await.unwrap();
        tx.send(Err(std::io::Error::other("lost shard"))).await.unwrap();
        drop(tx);
        let items: Vec<_> = after_first_block(rx).await.unwrap().collect().await;
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].as_ref().unwrap(), &Bytes::from_static(b"ab"));
        assert!(items[1].is_err());
    }

    #[tokio::test]
    async fn an_empty_object_is_an_empty_stream() {
        let (tx, rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(4);
        drop(tx);
        assert_eq!(after_first_block(rx).await.unwrap().count().await, 0);
    }
}
