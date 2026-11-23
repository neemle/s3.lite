use crate::internal::grid::connection::{Connection, IntoErr, err_disconnected, grid_log_if, unix_nano_now};
use crate::internal::grid::handlers::{RemoteErr, SubHandlerID, is_remote_err};
use crate::internal::grid::msg::{
    FLAG_CR_CXXH3, FLAG_EOF, FLAG_SUBROUTE, Flags, HandlerID, Message, OP_CONNECT_MUX,
    OP_DISCONNECT_SERVER_MUX, OP_PING, OP_REQUEST, OP_UNBLOCK_SRV_MUX, PongMsg, encoded,
};
use s3lite_ctx::Ctx;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use tokio::sync::mpsc;
use crate::internal::grid::grid::ended_with;
use crate::internal::grid::stream::Stream;
use s3lite_types::cmd::byte_pool::{get_byte_buffer_cap, put_byte_buffer};
use crate::internal::grid::errors::MuxProtoError;
use anyhow::anyhow;
use crate::internal::grid::muxclient::chan_tx::ChanTx;
use crate::internal::grid::muxclient::muxclient_functions::tick_opt;
use crate::internal::grid::muxclient::mux_client_resp::MuxClientResp;
use crate::internal::grid::muxclient::mux_client::MuxClient;
use crate::internal::grid::muxclient::response::Response;

impl MuxClient {
// Hands one server response to the requester and unblocks the server, pinging while the requester is slow.
    // False when the stream is over.
    pub(super) async fn deliver_response(
        &self,
        resp_handler: &ChanTx<Response>,
        resp: Response,
        ping_timer: &mut Option<tokio::time::Interval>,
    ) -> bool {
        let mut resp = Some(resp);
        // sendResp:
        loop {
            tokio::select! {
                permit = resp_handler.reserve() => {
                    if let Some(held) = permit {
                        held.send(resp.take().unwrap());
                        self.unblock_server();
                    }
                    return true;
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
            drop(state);
            self.add_error_non_blocking_close(resp_handler, err_disconnected());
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
            if let Some(message) = response.msg.take() {
                put_byte_buffer(message);
            }
            response.msg = None;
            response.err = Some(MuxProtoError::IncorrectSequence.to_string().into_err());
            self.add_response(response);
            return;
        }
        self.last_pong.store(unix_nano_now(), Ordering::SeqCst);
        // keep the payload to recycle it if the response could not be delivered
        let _ok = self.add_response(response);
        // (Go: if !ok { PutByteBuffer(r.Msg) }; payload ownership moved into addResponse)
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
        let sent = match &state.resp_wait {
            Some(sender) => sender.try_send(response),
            None => Err(response),
        };
        if sent.is_ok() {
            if has_err {
                self.close_locked(&mut state);
            }
            return true;
        }
        let error = anyhow!("INTERNAL ERROR: Response was blocked");
        grid_log_if(&self.ctx, error);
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
