//! Streamed replies of the admin API (trace, console log, metrics, health info, speed tests): the work of the handler runs
//! in a task that writes chunks into a channel, and the channel is the body of the reply. The reply starts at once; what
//! goes wrong after that can only end the stream.
//!
//! The task ends when the client goes away: the body is dropped, the context of the task is cancelled and [`StreamOut::send`]
//! answers false. [`pump`] is the usual loop of such a task: it forwards what a channel yields, writes a filler when the
//! channel is idle and stops when the client is gone.
use super::super::*;
use super::admin::{AdminCall, AdminResult};
use super::reply::set_header;
use axum::body::Body;
use axum::response::Response;
use bytes::Bytes;
use s3lite_ctx::Ctx;
use std::future::Future;
use std::time::Duration;
use tokio::sync::mpsc;

/// Chunks that may wait for a slow client before the writer of the stream has to wait.
const CHUNKS: usize = 16;

/// What the client is told about the body of a stream.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StreamKind {
    /// Server-sent style events (`text/event-stream`, no caching, no proxy buffering): trace and console log.
    Event,
    /// Lines of JSON (`application/json`): speed tests, metrics, health info.
    JsonLines,
}

/// The writing end of a streamed reply.
#[derive(Clone)]
pub struct StreamOut {
    tx: mpsc::Sender<Bytes>,
}

impl StreamOut {
    /// The two ends of a streamed reply: what is written and the body that carries it.
    pub(crate) fn channel() -> (StreamOut, mpsc::Receiver<Bytes>) {
        let (tx, rx) = mpsc::channel::<Bytes>(CHUNKS);
        (StreamOut { tx }, rx)
    }

    /// Writes a chunk; false when the client is gone (the stream is over then).
    pub async fn send(&self, chunk: impl Into<Bytes>) -> bool {
        self.tx.send(chunk.into()).await.is_ok()
    }

    /// Waits until the client is gone.
    pub(crate) async fn closed(&self) {
        self.tx.closed().await;
    }

}

/// The JSON encoding of a value followed by a newline (one line of a stream).
pub fn json_line<T: serde::Serialize>(value: &T) -> Option<Vec<u8>> {
    serde_json::to_vec(value).ok().map(|mut line| {
        line.push(b'\n');
        line
    })
}

/// 200 with the JSON encoding of the value and a newline (a reply that is not streamed).
pub fn ok_json_line<T: serde::Serialize>(call: &AdminCall, value: &T) -> AdminResult {
    // (only the thin part is generic)
    ok_line(call, json_line(value))
}

fn ok_line(call: &AdminCall, line: Option<Vec<u8>>) -> AdminResult {
    match line {
        Some(line) => call.ok_bytes(line),
        None => Err(call.fail(ERR_INTERNAL_ERROR)),
    }
}

/// Cancels its context when dropped.
struct CancelOnDrop(Ctx);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// The body stream of the reply; once the body is dropped (the client is gone) the context of the task is cancelled.
struct Feed {
    rx: mpsc::Receiver<Bytes>,
    _gone: CancelOnDrop,
}

/// Answers 200 with a streamed body at once and runs `run` in a task that writes it. `run` gets the writing end and a context
/// of its own (a child of the request context): it is cancelled when the client goes away and when the task is done.
pub fn stream_reply<F, Fut>(call: &AdminCall, kind: StreamKind, run: F) -> Response
where
    F: FnOnce(StreamOut, Ctx) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let (out, receiver) = StreamOut::channel();
    let ctx = call.ctx.child();
    let task_ctx = ctx.clone();
    tokio::spawn(async move {
        let _end = CancelOnDrop(task_ctx.clone());
        run(out, task_ctx).await;
    });
    let mut resp = Response::new(feed_body(Feed { rx: receiver, _gone: CancelOnDrop(ctx) }));
    set_stream_headers(&mut resp, kind);
    resp
}

/// The body of a streamed reply: what the task writes, until the task is done; the feed goes with the body.
fn feed_body(feed: Feed) -> Body {
    let body = futures::stream::unfold(feed, |mut feed| async move { feed.rx.recv().await.map(|chunk| (Ok::<_, std::io::Error>(chunk), feed)) });
    Body::from_stream(futures::StreamExt::fuse(body))
}

fn set_stream_headers(resp: &mut Response, kind: StreamKind) {
    match kind {
        StreamKind::Event => {
            set_header(resp, "content-type", "text/event-stream");
            set_header(resp, "cache-control", "no-cache"); // nginx to turn off buffering
            set_header(resp, "x-accel-buffering", "no");
        }
        StreamKind::JsonLines => set_header(resp, "content-type", "application/json"),
    }
}

/// What [`pump`] asks the encoder about.
pub enum Frame<T> {
    /// An item of the channel.
    Item(T),
    /// Nothing came for one tick: the filler that keeps the client from disconnecting, or nothing.
    Idle,
}

/// The encoder of a stream whose items are chunks already (trace entries, log lines): they are forwarded as they are, and
/// the filler is written when nothing came.
pub fn chunk_frames(filler: &'static [u8]) -> impl FnMut(Frame<Vec<u8>>) -> Option<Bytes> {
    move |frame| match frame {
        Frame::Item(chunk) => Some(Bytes::from(chunk)),
        Frame::Idle => Some(Bytes::from_static(filler)),
    }
}

/// The items of one channel with their encoder, as [`pump_frames`] reads them (one instance of the loop for every item type).
trait Frames: Send {
    /// The next item of the channel, encoded; `None` when the channel is closed.
    fn next(&mut self) -> futures::future::BoxFuture<'_, Option<Option<Bytes>>>;
    /// The filler of one idle tick.
    fn idle(&mut self) -> Option<Bytes>;
}

struct Channel<T, E> {
    receiver: mpsc::Receiver<T>,
    encode: E,
}

impl<T: Send, E: FnMut(Frame<T>) -> Option<Bytes> + Send> Frames for Channel<T, E> {
    fn next(&mut self) -> futures::future::BoxFuture<'_, Option<Option<Bytes>>> {
        Box::pin(async move { self.receiver.recv().await.map(|item| (self.encode)(Frame::Item(item))) })
    }

    fn idle(&mut self) -> Option<Bytes> {
        (self.encode)(Frame::Idle)
    }
}

/// What woke the loop of [`pump_frames`].
enum Wake {
    Item(Option<Option<Bytes>>),
    Tick,
}

/// Forwards the items of `receiver` to the client, encoded by `encode` (`None` writes nothing), and asks `encode` for a filler
/// whenever the channel was empty for `tick`. Returns when the channel is closed, the context is cancelled or the client
/// is gone.
pub async fn pump<T: Send>(out: &StreamOut, ctx: &Ctx, receiver: mpsc::Receiver<T>, tick: Duration, encode: impl FnMut(Frame<T>) -> Option<Bytes> + Send) {
    pump_frames(out, ctx, tick, &mut Channel { receiver, encode }).await;
}

async fn pump_frames(out: &StreamOut, ctx: &Ctx, tick: Duration, frames: &mut dyn Frames) {
    let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + tick, tick);
    loop {
        // The end of the stream is asked first, then what is queued: a filler only goes out when nothing is.
        let wake = tokio::select! {
            biased;
            () = ctx.cancelled() => return,
            () = out.closed() => return,
            item = frames.next() => Wake::Item(item),
            _ = ticker.tick() => Wake::Tick,
        };
        let chunk = match wake {
            Wake::Item(Some(chunk)) => chunk,
            Wake::Item(None) => return,
            Wake::Tick => frames.idle(),
        };
        // nothing to write counts as written
        if !futures::future::OptionFuture::from(chunk.map(|chunk| out.send(chunk))).await.unwrap_or(true) {
            return;
        }
    }
}
