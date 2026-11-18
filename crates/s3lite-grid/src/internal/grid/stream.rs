//! PORT OF go-src/internal/grid/stream.go (114 lines)
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use super::*;
use crate::prelude::*;

use s3lite_errkit::Shared;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;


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
    pub cancel: Option<Ctx>, // context.Ctx

    pub mux_id: u64,
    pub ctx: Ctx,
}

impl Stream {
    // context.Cause(s.ctx)
    fn underlying_cause(&self) -> Error {
        self.ctx.cause_err().unwrap_or_else(|| anyhow!("context canceled"))
    }

    // Results returns the results from the remote server one by one.
    // If any error is returned by the callback, the stream will be canceled.
    // If the context is canceled, the stream will be canceled.
    pub async fn results(&mut self, mut next: impl FnMut(Vec<u8>) -> Result<()>) -> Result<()> {
        self.results_async(move |bytes: Vec<u8>| std::future::ready(next(bytes))).await
    }

    // ResultsAsync is Results with an async per-response callback (awaited between responses, so the callback can
    // apply backpressure or await channel sends without blocking a runtime thread).
    pub async fn results_async<Fut: std::future::Future<Output = Result<()>>>(&mut self, mut next: impl FnMut(Vec<u8>) -> Fut) -> Result<()> {
        let mut done = false;
        let res = self.deliver_responses(&mut next, &mut done).await;
        // defer func()
        if let Some(cancel) = &self.cancel {
            cancel.cancel_with_cause(res.as_ref().err().map(Shared::error));
        }

        if !done {
            // Drain channel.
            while let Some(_) = self.responses.recv().await {}
        }
        res.map_err(|shared| shared.error())
    }

    // Calls `next` for every response until the stream ends (`done` is set when the response channel closed).
    async fn deliver_responses<Fut: std::future::Future<Output = Result<()>>>(
        &mut self,
        next: &mut impl FnMut(Vec<u8>) -> Fut,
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
                        if let Some(cancel) = &self.cancel { cancel.cancel_with_cause(Some(shared.error())); }
                        return Err(shared);
                    }
                }
            }
        }
    }

    // Done will return a channel that will be closed when the stream is done.
    // This mirrors context.Done().
    pub fn done(&self) -> CancellationToken {
        self.ctx.to_token()
    }

    // Err will return the error that caused the stream to end.
    // This mirrors context.Err().
    pub fn err(&self) -> Option<Error> {
        self.ctx.err().map(Into::into)
    }
}
