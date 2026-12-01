//! SelectObjectContent, step by step like the old `SelectObjectContentHandler`: authorization (also with every tag set the
//! policies could depend on), the read lock the engine keeps for the whole evaluation, the stored info with its tags, the
//! request handed to the engine (the typed request of s3s is serialized back to the XML the engine parses), the SSE
//! headers, and the evaluation on its own task whose frames reach the client as typed events.
use crate::ctx::Cx;
use crate::sure::sure;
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
use s3lite_services::internal::ioutil::IoReadCloser;
use s3lite_services::internal::s3select::{self, new_object_read_seek_closer, new_s3_select, ObjectReadSeekCloser, S3Select};
use s3lite_services::internal::event;
use s3lite_services::pkg::policy;
use s3lite_types::cmd::{HTTPRangeSpec, ObjectInfo};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::api_errors::{ERR_NO_SUCH_KEY, ERR_NONE, ERR_UNSUPPORTED_RANGE_HEADER};
use s3s::dto::{SelectObjectContentEvent, SelectObjectContentEventStream, SelectObjectContentInput, SelectObjectContentOutput};
use s3s::{S3Error, S3ErrorCode, S3Request, S3Response, S3Result};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};
use tokio::sync::mpsc;

type Item = S3Result<SelectObjectContentEvent>;

/// Frames in flight between the engine task and the response body: the engine waits when the client reads slowly.
const IN_FLIGHT: usize = 8;

pub(crate) async fn select_object_content(
    req: S3Request<SelectObjectContentInput>,
) -> S3Result<S3Response<SelectObjectContentOutput>> {
    let i = &req.input;
    let reader = Read::open(Cx::of(&req), (&i.bucket, &i.key), req.credentials.is_none()).await?;
    if !reader.cx.head.value(xhttp::RANGE).is_empty() {
        return Err(reader.cx.deny(ERR_UNSUPPORTED_RANGE_HEADER));
    }
    let held = Held::take(&reader).await?;
    let mut object_info = stat(&reader, &held.ctx()).await?;
    reader.authorize_existing(&object_info.user_tags).await?;
    reader.filter_lock(&mut object_info).await;
    if let (_, Some(error)) = decrypt_object_info((reader.cx.state.host_ports(), &reader.cx.ctx), &mut object_info, Some(&reader.cx.head)).await {
        return Err(reader.cx.fail(&error));
    }
    let mut sink = Sink::default();
    // an SSE-C object was opened with its key by the decryption above
    sse_headers(&mut sink.headers, &reader.cx.head.headers, &object_info);
    let engine = open_engine(&reader, &held.ctx(), &object_info, &i.request)?;
    let args = reader.event_args(event::OBJECT_ACCESSED_GET, &object_info, &mut sink.headers).await;
    let mut response = S3Response::new(SelectObjectContentOutput { payload: Some(evaluate(reader.cx.state, engine, held, args)) });
    sink.apply(&mut response);
    Ok(response)
}

/// The read lock of the object, held until the evaluation is over (it moves to the task that runs it).
struct Held {
    lock: Arc<dyn RWLocker>,
    lock_ctx: LockContext,
}

impl Held {
    /// Takes the read lock here so that the lower-level calls of the evaluation do not need to.
    async fn take(reader: &Read) -> S3Result<Held> {
        let lock = reader.cx.objects.new_object_ns_lock(&reader.bucket, &reader.key);
        let lock_ctx = lock.get_r_lock(&reader.cx.ctx, &reader.cx.state.infra.operation_timeout).await.map_err(|error| reader.cx.fail(&error))?;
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
async fn stat(reader: &Read, ctx: &Ctx) -> S3Result<ObjectInfo> {
    let mut options = reader.opts.clone();
    options.no_lock = true;
    match reader.cx.objects.get_object_info(ctx, &reader.bucket, &reader.key, options).await {
        Ok(oi) => Ok(oi),
        Err(error) => Err(read_failure(reader, &error).await),
    }
}

async fn read_failure(reader: &Read, err: &Error) -> S3Error {
    let context = &reader.cx;
    let code = authorize_versioned_request_with_unread_tags(&context.auth(), &context.ctx, &context.head, (policy::GET_OBJECT_ACTION, &reader.opts.version_id), err).await;
    if code == ERR_NONE {
        return context.fail(err);
    }
    if s3lite_services::cmd::to_api_error(&context.ctx, err).code == "NoSuchKey" && reader.anonymous_may_list().await {
        return context.deny(ERR_NO_SUCH_KEY);
    }
    context.deny(code)
}

/// The engine for the request, opened on the object.
fn open_engine(reader: &Read, ctx: &Ctx, oi: &ObjectInfo, request: &s3s::dto::SelectObjectContentRequest) -> S3Result<S3Select> {
    let context = &reader.cx;
    let size = oi.get_actual_size().map_err(|error| context.fail(&error))?;
    let xml = request_xml(request);
    let request = new_s3_select(&mut xml.as_slice()).map_err(|error| select_error(reader, &error))?;
    request.open(Box::new(object_reader(reader, ctx, size))).map_err(|error| select_error(reader, &error))
}

/// The request in the XML form the engine parses (s3s parsed the body into its typed request).
fn request_xml(request: &s3s::dto::SelectObjectContentRequest) -> Vec<u8> {
    let mut out = Vec::new();
    // the request was read from a document: it is written to memory without a failure
    sure(s3s::xml::Serialize::serialize(request, &mut s3s::xml::Serializer::new(&mut out)));
    out
}

/// An error of the engine: its own error codes (and statuses) for what is wrong with the request or the data.
fn select_error(reader: &Read, err: &Error) -> S3Error {
    let Some((code, message, status)) = s3select::as_select_error(err) else { return reader.cx.fail(err) };
    let mut error = S3Error::with_message(S3ErrorCode::from_bytes(code.as_bytes()).unwrap_or(S3ErrorCode::InternalError), message);
    http::StatusCode::from_u16(u16::try_from(status).unwrap_or(500)).into_iter().for_each(|status| error.set_status_code(status));
    error.set_request_id(reader.cx.info().request_id.clone());
    error
}

/// The object as the engine reads it: segments from an offset, each opened without the namespace lock (held already).
fn object_reader(rd: &Read, ctx: &Ctx, size: i64) -> ObjectReadSeekCloser {
    let (objects, ctx) = (rd.cx.objects.clone(), ctx.clone());
    let (bucket, key) = (rd.bucket.clone(), rd.key.clone());
    let (header, options) = (rd.cx.head.headers.clone(), rd.opts.clone());
    new_object_read_seek_closer(
        Box::new(move |offset: i64| {
            let rs = HTTPRangeSpec { is_suffix_length: false, start: offset, end: -1 };
            let mut options = options.clone();
            options.no_lock = true;
            let request = ReadRequest { rs: Some(rs), headers: header.clone() };
            // The segment reader is sync (io.ReadCloser); bridge the async object layer call.
            let gr = block_on_sync(objects.get_object_n_info(&ctx, ObjectRef::new(&bucket, &key), request, options))?;
            let reader: Box<dyn IoReadCloser + Send> = Box::new(SyncGetObjectReader(gr));
            Ok(reader)
        }),
        size,
    )
}

/// An evaluation error can return before the message writer task releases its output.
pub(crate) async fn evaluate_with_sink(
    engine: &mut S3Select,
    sink: Arc<Mutex<s3select::ResponseSink>>,
) -> anyhow::Result<()> {
    let result = engine.evaluate(sink.clone()).await;
    if result.is_err() {
        // Release the response or restore spool immediately. The next write to the empty fixed buffer stops the writer.
        *sink.lock() = Box::new(std::io::Cursor::new(Box::<[u8]>::default()));
    }
    result
}

/// Runs the evaluation on its own task: the frames the engine writes become the events of the response, the read lock is
/// released at the end and an access event follows a completed result.
fn evaluate(state: &'static AppState, mut engine: S3Select, held: Held, args: s3lite_services::cmd::EventArgs) -> SelectObjectContentEventStream {
    let (sender, receiver) = mpsc::channel::<Item>(IN_FLIGHT);
    tokio::spawn(async move {
        let completed = Arc::new(AtomicBool::new(false));
        let sink: s3select::ResponseSink = Box::new(FrameWriter {
            tx: sender.clone(),
            decoder: FrameDecoder::default(),
            completed: completed.clone(),
        });
        let evaluated = evaluate_with_sink(&mut engine, Arc::new(Mutex::new(sink))).await;
        let _ = engine.close();
        drop(held);
        match evaluated {
            // The engine also returns Ok after writing a terminal error frame.
            Ok(()) if completed.load(Ordering::Relaxed) => send_event_to(state, args),
            Ok(()) => {}
            Err(error) => {
                // A panic of the evaluation: the response started already, so the error travels in the stream.
                let _ = sender.send(Err(from_err(&Ctx::background(), &error))).await;
            }
        }
    });
    SelectObjectContentEventStream::new(Events(receiver))
}

/// What the engine writes to: decodes the frames and hands the events to the response stream (waiting while the client
/// reads slowly; an error ends the engine when the client is gone).
struct FrameWriter {
    tx: mpsc::Sender<Item>,
    decoder: FrameDecoder,
    completed: Arc<AtomicBool>,
}

impl std::io::Write for FrameWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        for event in self.decoder.push(bytes) {
            let end = matches!(&event, Ok(SelectObjectContentEvent::End(_)));
            let sender = self.tx.clone();
            block_on_sync(async move { sender.send(event).await }).map_err(|_| std::io::Error::other("client is gone"))?;
            if end {
                self.completed.store(true, Ordering::Relaxed);
            }
        }
        Ok(bytes.len())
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

#[cfg(test)]
mod terminal_event_tests;

#[cfg(test)]
mod tests;
