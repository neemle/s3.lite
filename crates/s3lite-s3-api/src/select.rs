//! SelectObjectContent, step by step like the old `SelectObjectContentHandler`: authorization (also with every tag set the
//! policies could depend on), the read lock the engine keeps for the whole evaluation, the stored info with its tags, the
//! request handed to the engine (the typed request of s3s is serialized back to the XML the engine parses), the SSE
//! headers, and the evaluation on its own task whose frames reach the client as typed events.
use http::HeaderMap;
use crate::errors::from_err;
use crate::frames::FrameDecoder;
use crate::read::{sse_headers, Read};
use crate::reply::Sink;
use anyhow::Error;
use futures::Stream;
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use s3lite_http::internal::http as xhttp;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::object::{ObjectRef, ReadRequest};
use s3lite_services::cmd::{ AppState,
    authorize_versioned_request_with_unread_tags, block_on_sync, send_event_to, decrypt_object_info, SyncGetObjectReader,
};
use s3lite_services::internal::crypto::Type;
use s3lite_services::internal::ioutil::IoReadCloser;
use s3lite_services::internal::s3select::{self, new_object_read_seek_closer, new_s3_select, ObjectReadSeekCloser, S3Select};
use s3lite_services::internal::{crypto, event};
use s3lite_services::pkg::policy;
use s3lite_types::cmd::{HTTPRangeSpec, ObjectInfo};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::api_errors::{ERR_NO_SUCH_KEY, ERR_NONE, ERR_UNSUPPORTED_RANGE_HEADER};
use s3s::dto::{SelectObjectContentEvent, SelectObjectContentEventStream, SelectObjectContentInput, SelectObjectContentOutput};
use s3s::{S3Error, S3ErrorCode, S3Request, S3Response, S3Result};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::sync::mpsc;

type Item = S3Result<SelectObjectContentEvent>;

/// Frames in flight between the engine task and the response body: the engine waits when the client reads slowly.
const IN_FLIGHT: usize = 8;

pub(crate) async fn select_object_content(
    req: S3Request<SelectObjectContentInput>,
) -> S3Result<S3Response<SelectObjectContentOutput>> {
    let i = &req.input;
    let rd = Read::open("SelectObject", &req, (&i.bucket, &i.key), true).await?;
    if !rd.cx.head.value(xhttp::RANGE).is_empty() {
        return Err(rd.cx.deny(ERR_UNSUPPORTED_RANGE_HEADER));
    }
    let held = Held::take(&rd).await?;
    let mut oi = stat(&rd, &held.ctx()).await?;
    rd.authorize_existing(&oi.user_tags).await?;
    rd.filter_lock(&mut oi).await;
    if let (_, Some(err)) = decrypt_object_info((&rd.cx.state.cfg, &rd.cx.ctx), &mut oi, Some(&rd.cx.head)).await {
        return Err(rd.cx.fail(&err));
    }
    let mut sink = Sink::default();
    encryption_headers(&rd, &oi, &mut sink.headers)?;
    let engine = open_engine(&rd, &held.ctx(), &oi, &i.request)?;
    let args = rd.event_args(event::OBJECT_ACCESSED_GET, &oi, &mut sink.headers).await;
    let mut resp = S3Response::new(SelectObjectContentOutput { payload: Some(evaluate(rd.cx.state, engine, held, args)) });
    sink.apply(&mut resp);
    Ok(resp)
}

/// The read lock of the object, held until the evaluation is over (it moves to the task that runs it).
struct Held {
    lock: Arc<dyn RWLocker>,
    lock_ctx: LockContext,
}

impl Held {
    /// Takes the read lock here so that the lower-level calls of the evaluation do not need to.
    async fn take(rd: &Read) -> S3Result<Held> {
        let lock = rd.cx.objects.new_object_ns_lock(&rd.bucket, &rd.key);
        let lock_ctx = lock.get_r_lock(&rd.cx.ctx, &rd.cx.state.infra.operation_timeout).await.map_err(|e| rd.cx.fail(&e))?;
        Ok(Held { lock, lock_ctx })
    }

    fn ctx(&self) -> Ctx {
        self.lock_ctx.context()
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.lock.r_unlock(self.lock_ctx.clone());
    }
}

/// The stored info (the lock is already held, so the read takes none). A failed read answers with what the caller may
/// know: AccessDenied unless the policies allow the read, NoSuchKey for an anonymous caller that may list the bucket.
async fn stat(rd: &Read, ctx: &Ctx) -> S3Result<ObjectInfo> {
    let mut opts = rd.opts.clone();
    opts.no_lock = true;
    match rd.cx.objects.get_object_info(ctx, &rd.bucket, &rd.key, opts).await {
        Ok(oi) => Ok(oi),
        Err(err) => Err(read_failure(rd, &err).await),
    }
}

async fn read_failure(rd: &Read, err: &Error) -> S3Error {
    let cx = &rd.cx;
    let code = authorize_versioned_request_with_unread_tags(&cx.auth(), &cx.ctx, &cx.head, (policy::GET_OBJECT_ACTION, &rd.opts.version_id), err).await;
    if code == ERR_NONE {
        return cx.fail(err);
    }
    if s3lite_services::cmd::to_api_error(&cx.ctx, err).code == "NoSuchKey" && rd.anonymous_may_list().await {
        return cx.deny(ERR_NO_SUCH_KEY);
    }
    cx.deny(code)
}

/// SSE response headers; an SSE-C object is only read by a caller that holds its key.
fn encryption_headers(rd: &Read, oi: &ObjectInfo, w: &mut HeaderMap) -> S3Result<()> {
    let cx = &rd.cx;
    if crypto::SSEC.is_encrypted(&oi.user_defined) {
        crypto::SSEC.unseal_object_key(&cx.head.headers, &oi.user_defined, &rd.bucket, &rd.key).map_err(|e| cx.fail(&e))?;
    }
    sse_headers(w, &cx.head.headers, oi);
    Ok(())
}

/// The engine for the request, opened on the object.
fn open_engine(rd: &Read, ctx: &Ctx, oi: &ObjectInfo, request: &s3s::dto::SelectObjectContentRequest) -> S3Result<S3Select> {
    let cx = &rd.cx;
    let size = oi.get_actual_size().map_err(|e| cx.fail(&e))?;
    let xml = request_xml(request).map_err(|e| cx.fail(&e))?;
    let mut engine = new_s3_select(&mut xml.as_slice()).map_err(|e| select_error(rd, &e))?;
    engine.open(Box::new(object_reader(rd, ctx, size))).map_err(|e| select_error(rd, &e))?;
    Ok(engine)
}

/// The request in the XML form the engine parses (s3s parsed the body into its typed request).
fn request_xml(request: &s3s::dto::SelectObjectContentRequest) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    s3s::xml::Serialize::serialize(request, &mut s3s::xml::Serializer::new(&mut out))?;
    Ok(out)
}

/// An error of the engine: its own error codes (and statuses) for what is wrong with the request or the data.
fn select_error(rd: &Read, err: &Error) -> S3Error {
    let Some((code, message, status)) = s3select::as_select_error(err) else { return rd.cx.fail(err) };
    let mut e = S3Error::with_message(S3ErrorCode::from_bytes(code.as_bytes()).unwrap_or(S3ErrorCode::InternalError), message);
    if let Ok(status) = http::StatusCode::from_u16(u16::try_from(status).unwrap_or(500)) {
        e.set_status_code(status);
    }
    if let Some(info) = s3lite_services::internal::logger::get_req_info(&rd.cx.ctx) {
        e.set_request_id(info.request_id.clone());
    }
    e
}

/// The object as the engine reads it: segments from an offset, each opened without the namespace lock (held already).
fn object_reader(rd: &Read, ctx: &Ctx, size: i64) -> ObjectReadSeekCloser {
    let (objects, ctx) = (rd.cx.objects.clone(), ctx.clone());
    let (bucket, key) = (rd.bucket.clone(), rd.key.clone());
    let (header, opts) = (rd.cx.head.headers.clone(), rd.opts.clone());
    new_object_read_seek_closer(
        Box::new(move |offset: i64| {
            let rs = HTTPRangeSpec { is_suffix_length: false, start: offset, end: -1 };
            let mut opts = opts.clone();
            opts.no_lock = true;
            let request = ReadRequest { rs: Some(rs), h: header.clone() };
            // The segment reader is sync (io.ReadCloser); bridge the async object layer call.
            let gr = block_on_sync(objects.get_object_n_info(&ctx, ObjectRef::new(&bucket, &key), request, opts))?;
            let reader: Box<dyn IoReadCloser + Send> = Box::new(SyncGetObjectReader(gr));
            Ok(reader)
        }),
        size,
    )
}

/// Runs the evaluation on its own task: the frames the engine writes become the events of the response, the read lock is
/// released at the end and the access event goes out.
fn evaluate(state: &'static AppState, mut engine: S3Select, held: Held, args: s3lite_services::cmd::EventArgs) -> SelectObjectContentEventStream {
    let (tx, rx) = mpsc::channel::<Item>(IN_FLIGHT);
    tokio::spawn(async move {
        let sink: s3select::ResponseSink = Box::new(FrameWriter { tx: tx.clone(), decoder: FrameDecoder::default() });
        let evaluated = engine.evaluate(Arc::new(Mutex::new(sink))).await;
        let _ = engine.close();
        drop(held);
        match evaluated {
            Ok(()) => send_event_to(state, args),
            Err(err) => {
                // A panic of the evaluation: the response started already, so the error travels in the stream.
                let _ = tx.send(Err(from_err(&Ctx::background(), &err))).await;
            }
        }
    });
    SelectObjectContentEventStream::new(Events(rx))
}

/// What the engine writes to: decodes the frames and hands the events to the response stream (waiting while the client
/// reads slowly; an error ends the engine when the client is gone).
struct FrameWriter {
    tx: mpsc::Sender<Item>,
    decoder: FrameDecoder,
}

impl std::io::Write for FrameWriter {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        for event in self.decoder.push(b) {
            let tx = self.tx.clone();
            block_on_sync(async move { tx.send(event).await }).map_err(|_| std::io::Error::other("client is gone"))?;
        }
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Events(mpsc::Receiver<Item>);

impl Stream for Events {
    type Item = Item;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Item>> {
        self.0.poll_recv(cx)
    }
}
