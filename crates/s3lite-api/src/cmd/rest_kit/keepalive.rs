//! Keep-alive replies: a long storage operation answers 200 at once and keeps the connection busy with a filler byte
//! every ten seconds until the operation is done. The body is `{' '}*`, then `0` (success) or `1` and the error text,
//! then the payload of a successful operation. The reading side is `waitForHTTPResponse` of the storage REST client.
use axum::body::Body;
use axum::response::Response;
use bytes::Bytes;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

const TICK: Duration = Duration::from_secs(10);

/// The operation behind a keep-alive reply: the payload that follows the success byte, or the error.
pub type KeepAlive = BoxFuture<'static, anyhow::Result<Vec<u8>>>;

/// Answers 200 with a streaming body that is fed while `work` runs (for an operation that consumes the request body, once
/// the body is read).
///
/// `body_read`: when the operation consumes the request body (CreateFile), the filler starts only once the body is
/// read (the token fires on end of the body or when the operation closes it), because a reply written earlier makes the
/// peer stop sending. `ctx` is the request context: it ends the wait for the body read.
pub async fn keepalive_response(work: KeepAlive, ctx: Ctx, body_read: Option<CancellationToken>) -> Response {
    let (sender, receiver) = mpsc::channel::<Bytes>(4);
    let (ready_tx, ready_rx) = oneshot::channel::<()>();
    let wait_for_body = body_read.is_some();
    tokio::spawn(feed(Feed { tx: sender, ok: true }, work, ctx, body_read, ready_tx));
    if wait_for_body {
        // The reply starts once the request body is read: an answer sent earlier makes the peer stop sending.
        let _ = ready_rx.await;
    }
    Response::new(receiver_body(receiver))
}

/// A body of the chunks a channel yields, until its senders are gone.
pub fn receiver_body(receiver: mpsc::Receiver<Bytes>) -> Body {
    let stream = futures::stream::unfold(receiver, |mut receiver| async move { receiver.recv().await.map(|chunk| (Ok::<_, std::io::Error>(chunk), receiver)) });
    Body::from_stream(futures::StreamExt::fuse(stream))
}

/// The writing end of the reply; once the client is gone it only swallows.
struct Feed {
    tx: mpsc::Sender<Bytes>,
    ok: bool,
}

impl Feed {
    async fn put(&mut self, chunk: Bytes) {
        if self.ok && self.tx.send(chunk).await.is_err() {
            self.ok = false;
        }
    }

    async fn finish(&mut self, result: anyhow::Result<Vec<u8>>) {
        match result {
            Ok(payload) => {
                let mut out = Vec::with_capacity(1 + payload.len());
                out.push(0u8);
                out.extend_from_slice(&payload);
                self.put(out.into()).await;
            }
            Err(error) => {
                let mut out = vec![1u8];
                out.extend_from_slice(error.to_string().as_bytes());
                self.put(out.into()).await;
            }
        }
    }
}

/// Waits until the request body is read (or the request ends); the result when the operation ended first.
async fn until_body_read(work: &mut KeepAlive, ctx: &Ctx, read: CancellationToken) -> Option<anyhow::Result<Vec<u8>>> {
    tokio::select! {
        result = &mut *work => Some(result),
        () = ctx.cancelled() => None,
        () = read.cancelled() => None,
    }
}

async fn feed(mut out: Feed, mut work: KeepAlive, ctx: Ctx, body_read: Option<CancellationToken>, ready: oneshot::Sender<()>) {
    let early = match body_read {
        Some(read) => until_body_read(&mut work, &ctx, read).await,
        None => None,
    };
    let _ = ready.send(());
    if let Some(result) = early {
        return out.finish(result).await;
    }
    let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + TICK, TICK);
    loop {
        tokio::select! {
            result = &mut work => return out.finish(result).await,
            _ = ticker.tick() => out.put(Bytes::from_static(b" ")).await,
        }
    }
}
