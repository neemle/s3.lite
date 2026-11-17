//! PORT OF go-src/internal/grid/stream.go (114 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use super::*;
use crate::prelude::*;

use s3lite_errkit::Shared;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;


// A Stream is a two-way stream.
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

    // Requests sent to the server.
    // If the handler is defined with 0 incoming capacity this will be nil.
    // Channel *must* be closed to signal the end of the stream.
    // If the request context is canceled, the stream will no longer process requests.
    // Requests sent cannot be used any further by the called.
    pub Requests: Option<mpsc::Sender<Vec<u8>>>,

    pub muxID: u64,
    pub ctx: Ctx,
}

impl Stream {
    // Send a payload to the remote server.
    pub async fn Send(&self, b: Vec<u8>) -> Result<()> {
        let Some(Requests) = &self.Requests else { return Err(anyhow!("stream does not accept requests")) };
        tokio::select! {
            r = Requests.send(b) => {
                match r {
                    Ok(()) => Ok(()),
                    Err(e) => Err(anyhow::Error::new(e)),
                }
            }
            _ = self.ctx.cancelled() => {
                Err(self.Cause())
            }
        }
    }

    // context.Cause(s.ctx)
    fn Cause(&self) -> Error {
        self.ctx.cause_err().unwrap_or_else(|| anyhow!("context canceled"))
    }

    // Results returns the results from the remote server one by one.
    // If any error is returned by the callback, the stream will be canceled.
    // If the context is canceled, the stream will be canceled.
    pub async fn Results(&mut self, mut next: impl FnMut(Vec<u8>) -> Result<()>) -> Result<()> {
        self.ResultsAsync(move |b: Vec<u8>| std::future::ready(next(b))).await
    }

    // ResultsAsync is Results with an async per-response callback (awaited between responses, so the callback can
    // apply backpressure or await channel sends without blocking a runtime thread).
    pub async fn ResultsAsync<Fut: std::future::Future<Output = Result<()>>>(&mut self, mut next: impl FnMut(Vec<u8>) -> Fut) -> Result<()> {
        let mut done = false;
        let res = self.deliverResponses(&mut next, &mut done).await;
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
    async fn deliverResponses<Fut: std::future::Future<Output = Result<()>>>(
        &mut self,
        next: &mut impl FnMut(Vec<u8>) -> Fut,
        done: &mut bool,
    ) -> std::result::Result<(), Shared> {
        let mut doneCh = true; // doneCh := s.ctx.Done(); set to nil after EOF
        loop {
            tokio::select! {
                _ = self.ctx.cancelled(), if doneCh => {
                    let e = self.Cause();
                    if !s3lite_errkit::has(&e, &StreamError::StreamEof) {
                        return Err(Shared::new(e));
                    }
                    // Fall through to be sure we have returned all responses.
                    doneCh = false;
                }
                resp = self.responses.recv() => {
                    let Some(resp) = resp else {
                        *done = true;
                        return Ok(());
                    };
                    let failure = match resp.Err {
                        Some(rerr) => Some(rerr),
                        None => next(resp.Msg.unwrap_or_default()).await.err(),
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
    pub fn Done(&self) -> CancellationToken {
        self.ctx.to_token()
    }

    // Err will return the error that caused the stream to end.
    // This mirrors context.Err().
    pub fn Err(&self) -> Option<Error> {
        self.ctx.err().map(Into::into)
    }
}
