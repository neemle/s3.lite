//! PORT OF go-src/internal/grid/stream.go (114 lines)
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use crate::internal::grid::grid::ended_with;
use crate::internal::grid::muxclient::{Response, StreamError};
use crate::prelude::{Error, Result};

use s3lite_errkit::Shared;
use futures::future::BoxFuture;
use tokio::sync::mpsc;


// A Stream is a stream of responses from a remote handler.
// All responses *must* be read by the caller.
// If the call is canceled through the context,
// the appropriate error will be returned.
pub struct Stream {
    // responses from the remote server.
    // Channel will be closed after error or when remote closes.
    // All responses *must* be read by the caller until either an error is returned or the channel is closed.
    // Canceling the context will cause the context cancellation error to be returned.
    pub responses: mpsc::Receiver<Response>,

    pub mux_id: u64,
    pub ctx: Ctx,
}

impl Stream {
    // context.Cause(s.ctx)
    fn underlying_cause(&self) -> Error {
        ended_with(&self.ctx)
    }

    // Results returns the results from the remote server one by one.
    // If any error is returned by the callback, the stream will be canceled.
    // If the context is canceled, the stream will be canceled.
    pub async fn results(&mut self, mut next: impl FnMut(Vec<u8>) -> Result<()> + Send) -> Result<()> {
        self.results_async(move |bytes: Vec<u8>| std::future::ready(next(bytes))).await
    }

    // ResultsAsync is Results with an async per-response callback (awaited between responses, so the callback can
    // apply backpressure or await channel sends without blocking a runtime thread).
    pub async fn results_async<'a, Fut: std::future::Future<Output = Result<()>> + Send + 'a>(&mut self, mut next: impl FnMut(Vec<u8>) -> Fut + Send + 'a) -> Result<()> {
        // (only the thin part is generic: one body for every kind of callback)
        self.deliver_all(&mut move |bytes: Vec<u8>| -> BoxFuture<'a, Result<()>> { Box::pin(next(bytes)) }).await
    }

    async fn deliver_all<'a>(&mut self, next: &mut (dyn FnMut(Vec<u8>) -> BoxFuture<'a, Result<()>> + Send + 'a)) -> Result<()> {
        let mut done = false;
        let res = self.deliver_responses(next, &mut done).await;
        // defer func()
        self.ctx.cancel_with_cause(res.as_ref().err().map(Shared::error));

        if !done {
            // Drain channel.
            while let Some(_) = self.responses.recv().await {}
        }
        res.map_err(|shared| shared.error())
    }

    // Calls `next` for every response until the stream ends (`done` is set when the response channel closed).
    async fn deliver_responses<'a>(
        &mut self,
        next: &mut (dyn FnMut(Vec<u8>) -> BoxFuture<'a, Result<()>> + Send + 'a),
        done: &mut bool,
    ) -> std::result::Result<(), Shared> {
        let mut done_ch = true; // doneCh := s.ctx.Done(); set to nil after EOF
        loop {
            tokio::select! {
                _ = self.ctx.cancelled(), if done_ch => {
                    let cause = self.underlying_cause();
                    if !s3lite_errkit::has(&cause, &StreamError::StreamEof) {
                        return Err(Shared::new(cause));
                    }
                    // Fall through to be sure we have returned all responses.
                    done_ch = false;
                }
                resp = self.responses.recv() => {
                    let Some(resp) = resp else {
                        *done = true;
                        return Ok(());
                    };
                    let failure = match resp.err {
                        Some(rerr) => Some(rerr),
                        None => next(resp.msg.unwrap_or_default()).await.err(),
                    };
                    if let Some(failure) = failure {
                        let shared = Shared::new(failure);
                        self.ctx.cancel_with_cause(Some(shared.error()));
                        return Err(shared);
                    }
                }
            }
        }
    }

}
