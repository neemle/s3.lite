//! GetObject: the object is opened with the conditions of the request checked inside the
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
use s3lite_services::cmd::{ AppState,
    authorize_versioned_request_with_existing_tags, authorize_versioned_request_with_potential_tags, current_replication_stats,
    EventArgs, get_decrypted_e_tag, GET_OBJECT_API, get_proxy_targets, LC_EVENT_SRC_S3_GET_OBJECT,
    proxy_get_to_replication_target, ProxyResult, repl_log_if, send_event_to, decrypt_object_info, error_resp_to_object_error,
};
use s3lite_services::internal::{crypto, event};
use s3lite_services::pkg::policy;
use s3lite_types::cmd::{
    is_err_bucket_not_found, is_err_invalid_range, is_err_object_not_found, is_err_precondition_failed, is_err_read_quorum,
    is_err_version_not_found, object_info_of_err, ObjectInfo,
};
use s3lite_types::reloc::api_errors::ERR_NONE;
use s3lite_types::reloc::readers::GetObjectReader;
use s3s::dto::{GetObjectInput, GetObjectOutput, StreamingBlob};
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
    rd.opts.check_precond_fn = Some(precondition_fn(&rd, gate.clone()));
    rd.opts.fast_get_obj_info = true;
    let (reader, proxied) = match open(&rd).await {
        Ok(gr) => (gr, false),
        Err(err) => recover(&rd, &gate, err).await?,
    };
    respond(rd, &gate, reader, proxied).await
}

async fn open(rd: &Read) -> anyhow::Result<GetObjectReader> {
    let request = ReadRequest { rs: rd.rs.clone(), h: rd.cx.head.headers.clone() };
    let target = ObjectRef::new(&rd.bucket, &rd.key);
    rd.cx.objects.get_object_n_info(&rd.cx.ctx, target, request, rd.opts.clone()).await
}

/// The object layer calls this with the stored info before it opens the data; true stops the read, the gate keeps why.
fn precondition_fn(rd: &Read, gate: Arc<Gate>) -> CheckPreconditionFn {
    let (cx, opts) = (Cx { ctx: rd.cx.ctx.clone(), head: rd.cx.head.clone(), objects: rd.cx.objects.clone(), state: rd.cx.state }, rd.opts.clone());
    let cx = Arc::new(cx);
    Arc::new(move |oi: ObjectInfo| -> futures::future::BoxFuture<'static, bool> {
        let (cx, opts, gate) = (cx.clone(), opts.clone(), gate.clone());
        Box::pin(async move {
            let verdict = judge(&cx, &opts, oi.clone()).await;
            let stop = verdict.is_some();
            gate.set(oi.user_tags, verdict);
            stop
        })
    })
}

/// Authorization with the stored tags, decryption of the info and the conditional headers, in this order.
async fn judge(cx: &Cx, opts: &ObjectOptions, mut oi: ObjectInfo) -> Option<S3Error> {
    let code = authorize_versioned_request_with_existing_tags(&cx.auth(), &cx.ctx, &cx.head, (policy::GET_OBJECT_ACTION, &opts.version_id), &oi.user_tags).await;
    if code != ERR_NONE {
        return Some(cx.deny(code));
    }
    if let (_, Some(err)) = decrypt_object_info((&cx.state.cfg, &cx.ctx), &mut oi, Some(&cx.head)).await {
        return Some(from_err(&cx.ctx, &err));
    }
    precond::verdict(cx, &oi, opts)
}

/// A read that failed: replication may serve it from a target, else the error is the answer (after the authorization
/// that decides between the namespace error and AccessDenied).
async fn recover(rd: &Read, gate: &Gate, err: Error) -> S3Result<(GetObjectReader, bool)> {
    let info = object_info_of_err(&err);
    let marker = info.as_ref().is_some_and(|i| i.delete_marker);
    let mut proxy = ProxyResult::default();
    if (is_err_object_not_found(&err) || is_err_version_not_found(&err) || is_err_read_quorum(&err)) && !marker {
        let (served, state) = proxy_get(rd).await;
        if let Some(reader) = served {
            return Ok((reader, true));
        }
        proxy = state;
    }
    Err(refuse(rd, gate, (&err, info.as_ref()), &proxy).await)
}

/// Proxies the read to a replication target when active-active replication is in place and the caller may read.
async fn proxy_get(rd: &Read) -> (Option<GetObjectReader>, ProxyResult) {
    let (state, cx) = (rd.cx.state, &rd.cx);
    let targets = get_proxy_targets(state, &cx.ctx, &rd.bucket, &rd.key, &rd.opts).await;
    let allowed = authorize_versioned_request_with_potential_tags(&cx.auth(), &cx.ctx, &cx.head, (policy::GET_OBJECT_ACTION, &rd.opts.version_id)).await;
    if targets.empty() || allowed != ERR_NONE {
        return (None, ProxyResult::default());
    }
    let stats = current_replication_stats(&state.repl);
    stats.inc_proxy(&rd.bucket, GET_OBJECT_API, false);
    let rs = rd.rs.as_ref();
    let (reader, proxy, failure) = proxy_get_to_replication_target(&state.cfg, &state.repl, &cx.ctx, &rd.bucket, &rd.key, rs, cx.head.headers.clone(), rd.opts.clone(), &targets).await;
    let failed = failure.is_some();
    if let Some(failure) = failure {
        stats.inc_proxy(&rd.bucket, GET_OBJECT_API, true);
        log_proxy_failure(rd, failure);
    }
    if !failed && proxy.proxy {
        return (reader, proxy);
    }
    if let Some(mut unserved) = reader {
        let _ = unserved.close();
    }
    (None, proxy)
}

fn log_proxy_failure(rd: &Read, failure: Error) {
    let text = failure.to_string();
    let err = error_resp_to_object_error(failure, &[&rd.bucket, &rd.key]);
    let expected = is_err_bucket_not_found(&err) || is_err_object_not_found(&err) || is_err_version_not_found(&err);
    if !(expected || is_err_precondition_failed(&err) || is_err_invalid_range(&err)) {
        let msg = format!("Proxying request (replication) failed for {}/{}({}) - {}", rd.bucket, rd.key, rd.opts.version_id, text);
        repl_log_if(&rd.cx.ctx, Some(anyhow::anyhow!(msg)), &[]);
    }
}

/// The error answer of a read that failed and was not served by a proxy.
async fn refuse(rd: &Read, gate: &Gate, failed: (&Error, Option<&ObjectInfo>), proxy: &ProxyResult) -> S3Error {
    // The precondition callback already decided (conditional header, authorization with the stored tags, decryption).
    if let Some(verdict) = gate.take_verdict() {
        return verdict;
    }
    let (err, info) = failed;
    let read_err: &Error = proxy.err.as_deref().unwrap_or(err);
    if let Err(denied) = rd.authorize_failed(gate.tags().as_deref(), read_err).await {
        return denied;
    }
    if let Some(proxy_err) = &proxy.err {
        return rd.cx.fail(proxy_err);
    }
    rd.marker_error(err, info, HeaderMap::new(), false).await
}

/// Closes the reader (and so releases the namespace lock it holds) unless the body task took it over.
struct Closing(Option<GetObjectReader>);

impl Closing {
    fn info(&self) -> ObjectInfo {
        self.0.as_ref().map(|g| g.obj_info.clone()).unwrap_or_default()
    }

    fn take(&mut self) -> Option<GetObjectReader> {
        self.0.take()
    }
}

impl Drop for Closing {
    fn drop(&mut self) {
        if let Some(mut gr) = self.0.take() {
            let _ = gr.close();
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
    encryption_headers(&rd, &mut sink.headers, &mut oi).await;
    rd.object_headers(&mut sink.headers, &oi).await?;
    let part_request = rd.rs.is_some() || rd.opts.part_number > 0;
    if part_request {
        sink.status = Some(::http::StatusCode::PARTIAL_CONTENT);
    }
    let args = rd.event_args(event::OBJECT_ACCESSED_GET, &oi, &mut sink.headers).await;
    let body = match reader.take() {
        Some(gr) => Some(open_body(&rd.cx, pump(rd.cx.state, gr, args)).await?),
        None => None,
    };
    Ok(reply(body, sink))
}

/// The checks of an opened object: authorization with its tags when the precondition callback did not see them, the
/// expiry rule and the replication heal queue (both only for the local copy).
async fn admit(rd: &Read, gate: &Gate, stored: &ObjectInfo, proxied: bool) -> S3Result<()> {
    if gate.tags().is_none() {
        rd.authorize_existing(&stored.user_tags).await?;
    }
    if !proxied {
        rd.expire_on_read(stored, LC_EVENT_SRC_S3_GET_OBJECT).await?;
        rd.queue_heal(stored).await;
    }
    Ok(())
}

/// SSE response headers of an encrypted object; the stored ETag of an SSE-C/KMS object is replaced by the one S3 shows.
async fn encryption_headers(rd: &Read, w: &mut HeaderMap, oi: &mut ObjectInfo) {
    let (_, encrypted) = crypto::is_encrypted(&oi.user_defined);
    if encrypted {
        sse_headers(w, &rd.cx.head.headers, oi);
        oi.e_tag = get_decrypted_e_tag(&rd.cx.state.cfg, &rd.cx.head.headers, oi, false).await;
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
fn pump(state: &'static AppState, mut gr: GetObjectReader, args: EventArgs) -> mpsc::Receiver<Result<Bytes, std::io::Error>> {
    let (tx, rx) = mpsc::channel(4);
    tokio::spawn(async move {
        let finished = stream(&mut gr, &tx).await;
        let _ = gr.close();
        if finished {
            send_event_to(state, args);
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
