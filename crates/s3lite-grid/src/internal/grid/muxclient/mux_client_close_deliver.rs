use crate::internal::grid::connection::{IntoErr, err_disconnected, grid_log_if, unix_nano_now};
use crate::internal::grid::handlers::RemoteErr;
use crate::internal::grid::msg::{
    Message, OP_PING, OP_UNBLOCK_SRV_MUX, PongMsg,
};
use crate::prelude::Error;
use std::time::Duration;
use std::sync::atomic::Ordering;
use s3lite_types::cmd::byte_pool::put_byte_buffer;
use crate::internal::grid::errors::MuxProtoError;
use anyhow::anyhow;
use crate::internal::grid::muxclient::ChanTx;
use crate::internal::grid::muxclient::tick_opt;
use crate::internal::grid::muxclient::MuxClientResp;
use crate::internal::grid::muxclient::MuxClient;
use crate::internal::grid::muxclient::Response;

impl MuxClient {
// Hands one server response to the requester and unblocks the server, pinging while the requester is slow.
    // False when the stream is over.
    pub(super) async fn deliver_response(
        &self,
        resp_handler: &ChanTx<Response>,
        resp: Response,
        ping_timer: &mut Option<tokio::time::Interval>,
    ) -> bool {
        // An error is the last thing a stream says.
        let last = resp.err.is_some();
        let mut resp = Some(resp);
        // sendResp:
        loop {
            tokio::select! {
                permit = resp_handler.reserve() => {
                    permit.into_iter().for_each(|held| {
                        held.send(resp.take().unwrap());
                        self.unblock_server();
                    });
                    return !last;
                }
                _ = self.ctx.cancelled() => {
                    // Client canceled. Don't block.
                    // Next loop will catch it.
                    return true;
                }
                _ = tick_opt(&mut *ping_timer) => {
                    if !self.do_ping(resp_handler) {
                        return false;
                    }
                    continue; // goto sendResp
                }
            }
        }
    }

pub(super) fn unblock_server(&self) {
        let mut state = self.resp_mu.lock();
        if !state.closed {
            let msg = Message { op: OP_UNBLOCK_SRV_MUX, mux_id: self.mux_id.load(Ordering::SeqCst), ..Default::default() };
            self.send_locked(&mut state, msg);
        }
    }

// doPing checks last ping time and sends another ping.
    pub(crate) fn do_ping(&self, resp_handler: &ChanTx<Response>) -> bool {
        let mut state = self.resp_mu.lock();
        if state.closed {
            // Already closed. This is not an error state;
            // we may just be delivering the last responses.
            return true;
        }

        // Only check ping when not closed.
        let got = Duration::from_nanos((unix_nano_now() - self.last_pong.load(Ordering::SeqCst)).max(0) as u64);
        if got > self.client_ping_interval * 2 {
            // under the same hold of the lock: the loop ends on this answer, so the reason has to be reported
            self.fail_locked(&mut state, resp_handler, err_disconnected());
            return false;
        }

        // Send new ping
        self.send_locked(&mut state, Message { op: OP_PING, mux_id: self.mux_id.load(Ordering::SeqCst), ..Default::default() });
        true
    }
}

impl MuxClient {
// checkSeq will check if sequence number is correct and increment it by 1.
    pub(crate) fn check_seq(&self, seq: u32) -> bool {
        let recv = self.recv_seq.load(Ordering::SeqCst);
        if seq != recv {
            self.add_response(Response { err: Some(MuxProtoError::IncorrectSequence.to_string().into_err()), msg: None });
            return false;
        }
        self.recv_seq.store(recv + 1, Ordering::SeqCst);
        true
    }

// response will send handleIncoming response to client.
    // may never block.
    // Should return whether the next call would block.
    pub(crate) fn response(&self, seq: u32, mut response: Response) {
        if !self.check_seq(seq) {
            response.msg.take().into_iter().for_each(put_byte_buffer);
            response.msg = None;
            response.err = Some(MuxProtoError::IncorrectSequence.to_string().into_err());
            self.add_response(response);
            return;
        }
        self.last_pong.store(unix_nano_now(), Ordering::SeqCst);
        // keep the payload to recycle it if the response could not be delivered
        let _ok = self.add_response(response);
    }

// error is a message from the server to disconnect.
    pub fn error(&self, err: RemoteErr) {
        self.add_response(Response { err: Some(Error::from(err)), msg: None });
    }

// The server accepted the mux; nothing to unblock, as no stream takes requests.
    pub(crate) fn ack(&self, seq: u32) {
        self.check_seq(seq);
    }

pub(crate) fn pong(&self, message: PongMsg) {
        if message.not_found || message.err.is_some() {
            let mut error = anyhow!("remote terminated call");
            if let Some(failure) = &message.err {
                error = anyhow!("remove pong failed: {failure:?}");
            }
            self.add_response(Response { err: Some(error), msg: None });
            return;
        }
        self.last_pong.store(unix_nano_now(), Ordering::SeqCst);
    }

// addResponse will add a response to the response channel.
    // This function will never block
    pub(crate) fn add_response(&self, response: Response) -> bool {
        let mut state = self.resp_mu.lock();
        if state.closed {
            return false;
        }
        let has_err = response.err.is_some();
        let refused = match &state.resp_wait {
            Some(sender) => sender.try_send(response).err(),
            None => Some(response),
        };
        let Some(refused) = refused else {
            if has_err {
                self.close_locked(&mut state);
            }
            return true;
        };
        grid_log_if(&self.ctx, anyhow!("INTERNAL ERROR: Response was blocked"));
        // A stream that loses a response is cut short. The loop of the stream hands on what is queued and then this: the
        // error the response carried, or one that says why. (A single call has its answer by then and reads no further.)
        state.lost = Some(refused.err.unwrap_or_else(|| anyhow!("INTERNAL ERROR: Response was blocked")));
        self.close_locked(&mut state);
        false
    }

// True once the client was closed (by `close`, an error response or the end of its connection).
    pub fn is_closed(&self) -> bool {
        self.resp_mu.lock().closed
    }

pub fn close(&self) {
        let mut state = self.resp_mu.lock();
        self.close_locked(&mut state);
    }

// A new connection of the remote replaces the one this call ran on: an unfinished call ends as when the connection is
    // lost, never like one the server finished.
    pub(crate) fn cut_off(&self) {
        let mut state = self.resp_mu.lock();
        if state.closed {
            return;
        }
        state.cut_off = true;
        self.cancel_fn.cancel_with_cause(Some(err_disconnected()));
        self.close_locked(&mut state);
    }

pub(crate) fn close_locked(&self, state: &mut MuxClientResp) {
        if state.closed {
            return;
        }
        // We hold the lock, so nobody can modify m.respWait while we're closing.
        if let Some(sender) = state.resp_wait.take() {
            sender.close(); // xioutil.SafeClose(m.respWait)
        }
        state.closed = true;
    }
}
