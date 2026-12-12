use super::{MuxClient, Response};
use crate::internal::grid::connection::err_disconnected;
use crate::internal::grid::grid::ended_with;
use crate::prelude::Result;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;

impl MuxClient {
// Waits for the reply, for the caller's own end (`own`) or for the end of the call.
    pub(super) async fn wait_for_response(&self, own: &Ctx, ch_rx: &mut mpsc::Receiver<Response>) -> Result<Vec<u8>> {
        let received = tokio::select! {
            received = ch_rx.recv() => received,
            _ = own.cancelled() => None,
            _ = self.ctx.cancelled() => None,
        };
        // A reply queued before the call ended is there now, even if the receiver was looked at first.
        self.round_trip_outcome(own, received.or_else(|| ch_rx.try_recv().ok()))
    }

// One rule, whatever woke the wait: the caller's own deadline or cancel first, else the reply that was delivered, else
    // what ended the call.
    fn round_trip_outcome(&self, own: &Ctx, reply: Option<Response>) -> Result<Vec<u8>> {
        if own.is_cancelled() {
            return Err(ended_with(own));
        }
        if reply.is_none() && self.ctx.is_cancelled() {
            return Err(ended_with(&self.ctx));
        }
        self.single_result(reply)
    }

pub(super) fn single_result(&self, response: Option<Response>) -> Result<Vec<u8>> {
        let Some(response) = response else {
            return Err(err_disconnected());
        };
        match response.err {
            Some(error) => Err(error),
            None => Ok(response.msg.unwrap_or_default()),
        }
    }
}
