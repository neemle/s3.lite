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

    /// Writes the JSON encoding of a value and a newline; false when the client is gone. A value that cannot be encoded
    /// is skipped.
    pub async fn send_json<T: serde::Serialize>(&self, v: &T) -> bool {
        match json_line(v) {
            Some(line) => self.send(line).await,
            None => true,
        }
    }

    /// Waits until the client is gone.
    pub async fn closed(&self) {
        self.tx.closed().await;
    }

    pub fn is_closed(&self) -> bool {
        self.tx.is_closed()
    }
}

/// The JSON encoding of a value followed by a newline (one line of a stream).
pub fn json_line<T: serde::Serialize>(v: &T) -> Option<Vec<u8>> {
    let mut line = serde_json::to_vec(v).ok()?;
    line.push(b'\n');
    Some(line)
}

/// 200 with the JSON encoding of the value and a newline (a reply that is not streamed).
pub fn ok_json_line<T: serde::Serialize>(c: &AdminCall, v: &T) -> AdminResult {
    match json_line(v) {
        Some(line) => c.ok_bytes(line),
        None => Err(c.fail(ErrInternalError)),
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
pub fn stream_reply<F, Fut>(c: &AdminCall, kind: StreamKind, run: F) -> Response
where
    F: FnOnce(StreamOut, Ctx) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let (tx, rx) = mpsc::channel::<Bytes>(CHUNKS);
    let ctx = c.ctx.child();
    let task_ctx = ctx.clone();
    tokio::spawn(async move {
        let _end = CancelOnDrop(task_ctx.clone());
        run(StreamOut { tx }, task_ctx).await;
    });
    let feed = Feed { rx, _gone: CancelOnDrop(ctx) };
    let body = futures::stream::unfold(feed, |mut feed| async move { feed.rx.recv().await.map(|b| (Ok::<_, std::io::Error>(b), feed)) });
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
pub async fn pump<T>(out: &StreamOut, ctx: &Ctx, mut rx: mpsc::Receiver<T>, tick: Duration, mut encode: impl FnMut(Frame<T>) -> Option<Bytes>) {
    let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + tick, tick);
    loop {
        let chunk = tokio::select! {
            item = rx.recv() => match item {
                Some(item) => encode(Frame::Item(item)),
                None => return,
            },
            _ = ticker.tick() => if rx.is_empty() { encode(Frame::Idle) } else { None },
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
        let (tx, rx) = mpsc::channel(CHUNKS);
        (StreamOut { tx }, rx)
    }

    #[tokio::test]
    async fn pump_forwards_items_and_ends_with_the_channel() {
        let (o, mut body) = out();
        let (tx, rx) = mpsc::channel::<u8>(4);
        tx.send(1).await.unwrap();
        tx.send(2).await.unwrap();
        drop(tx);
        pump(&o, &Ctx::background(), rx, Duration::from_secs(60), |f| match f {
            Frame::Item(n) => Some(Bytes::from(vec![n])),
            Frame::Idle => None,
        })
        .await;
        drop(o);
        assert_eq!(body.recv().await.unwrap().as_ref(), [1]);
        assert_eq!(body.recv().await.unwrap().as_ref(), [2]);
        assert!(body.recv().await.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn pump_writes_the_filler_when_idle_and_stops_when_the_client_is_gone() {
        let (o, mut body) = out();
        let (_tx, rx) = mpsc::channel::<u8>(4);
        let o2 = o.clone();
        let task = tokio::spawn(async move {
            pump(&o2, &Ctx::background(), rx, Duration::from_secs(1), |f| match f {
                Frame::Item(_) => None,
                Frame::Idle => Some(Bytes::from_static(b" ")),
            })
            .await;
        });
        assert_eq!(body.recv().await.unwrap().as_ref(), b" ");
        assert_eq!(body.recv().await.unwrap().as_ref(), b" ");
        drop(body); // the client goes away
        task.await.unwrap();
        assert!(o.is_closed());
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
        let (o, _body) = out();
        let (_tx, rx) = mpsc::channel::<u8>(4);
        let ctx = Ctx::background().child();
        ctx.cancel();
        pump(&o, &ctx, rx, Duration::from_secs(60), |_| None).await;
    }
}
