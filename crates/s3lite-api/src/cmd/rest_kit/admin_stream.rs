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
    /// Writes a chunk; false when the client is gone (the stream is over then).
    pub async fn send(&self, chunk: impl Into<Bytes>) -> bool {
        self.tx.send(chunk.into()).await.is_ok()
    }

    /// Waits until the client is gone.
    pub async fn closed(&self) {
        self.tx.closed().await;
    }

}

/// The JSON encoding of a value followed by a newline (one line of a stream).
pub fn json_line<T: serde::Serialize>(value: &T) -> Option<Vec<u8>> {
    let mut line = serde_json::to_vec(value).ok()?;
    line.push(b'\n');
    Some(line)
}

/// 200 with the JSON encoding of the value and a newline (a reply that is not streamed).
pub fn ok_json_line<T: serde::Serialize>(call: &AdminCall, value: &T) -> AdminResult {
    match json_line(value) {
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
    let (sender, receiver) = mpsc::channel::<Bytes>(CHUNKS);
    let ctx = call.ctx.child();
    let task_ctx = ctx.clone();
    tokio::spawn(async move {
        let _end = CancelOnDrop(task_ctx.clone());
        run(StreamOut { tx: sender }, task_ctx).await;
    });
    let feed = Feed { rx: receiver, _gone: CancelOnDrop(ctx) };
    let body = futures::stream::unfold(feed, |mut feed| async move { feed.rx.recv().await.map(|chunk| (Ok::<_, std::io::Error>(chunk), feed)) });
    let mut resp = Response::new(Body::from_stream(futures::StreamExt::fuse(body)));
    set_stream_headers(&mut resp, kind);
    resp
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

/// Forwards the items of `rx` to the client, encoded by `encode` (`None` writes nothing), and asks `encode` for a filler
/// whenever the channel was empty for `tick`. Returns when the channel is closed, the context is cancelled or the client
/// is gone.
pub async fn pump<T>(out: &StreamOut, ctx: &Ctx, mut receiver: mpsc::Receiver<T>, tick: Duration, mut encode: impl FnMut(Frame<T>) -> Option<Bytes>) {
    let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + tick, tick);
    loop {
        let chunk = tokio::select! {
            item = receiver.recv() => match item {
                Some(item) => encode(Frame::Item(item)),
                None => return,
            },
            _ = ticker.tick() => if receiver.is_empty() { encode(Frame::Idle) } else { None },
            () = ctx.cancelled() => return,
            () = out.closed() => return,
        };
        if let Some(chunk) = chunk
            && !out.send(chunk).await
        {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_line_ends_with_a_newline() {
        assert_eq!(json_line(&serde_json::json!({"a": 1})).unwrap(), b"{\"a\":1}\n");
    }

    fn out() -> (StreamOut, mpsc::Receiver<Bytes>) {
        let (sender, receiver) = mpsc::channel(CHUNKS);
        (StreamOut { tx: sender }, receiver)
    }

    #[tokio::test]
    async fn pump_forwards_items_and_ends_with_the_channel() {
        let (output, mut body) = out();
        let (sender, receiver) = mpsc::channel::<u8>(4);
        sender.send(1).await.unwrap();
        sender.send(2).await.unwrap();
        drop(sender);
        pump(&output, &Ctx::background(), receiver, Duration::from_secs(60), |f| match f {
            Frame::Item(n) => Some(Bytes::from(vec![n])),
            Frame::Idle => None,
        })
        .await;
        drop(output);
        assert_eq!(body.recv().await.unwrap().as_ref(), [1]);
        assert_eq!(body.recv().await.unwrap().as_ref(), [2]);
        assert!(body.recv().await.is_none());
    }

    #[test]
    fn chunk_frames_forward_chunks_and_fill_when_idle() {
        let mut frames = chunk_frames(b" ");
        assert_eq!(frames(Frame::Item(b"x
".to_vec())).unwrap().as_ref(), b"x
");
        assert_eq!(frames(Frame::Idle).unwrap().as_ref(), b" ");
    }

    #[tokio::test]
    async fn pump_stops_when_the_context_is_cancelled() {
        let (output, _body) = out();
        let (_tx, receiver) = mpsc::channel::<u8>(4);
        let ctx = Ctx::background().child();
        ctx.cancel();
        pump(&output, &ctx, receiver, Duration::from_secs(60), |_| None).await;
    }
}
