use crate::internal::grid::connection::{Connection, err_disconnected, unix_nano_now};
use crate::internal::grid::handlers::{SubHandlerID, is_remote_err};
use crate::internal::grid::msg::{
    FLAG_CR_CXXH3, FLAG_EOF, FLAG_SUBROUTE, Flags, HandlerID, Message, OP_CONNECT_MUX,
    OP_DISCONNECT_SERVER_MUX, OP_REQUEST, encoded,
};
use s3lite_ctx::Ctx;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use tokio::sync::mpsc;
use crate::internal::grid::grid::ended_with;
use crate::internal::grid::stream::Stream;
use s3lite_types::cmd::byte_pool::get_byte_buffer_cap;
use crate::internal::grid::muxclient::ChanTx;
use crate::internal::grid::muxclient::muxclient_functions::{deliver_error_and_close, tick_opt};
use crate::internal::grid::muxclient::MuxClientResp;
use crate::internal::grid::muxclient::Response;
use crate::internal::grid::muxclient::StreamError;

// muxClient is a stateful connection to a remote.
pub struct MuxClient {
    pub mux_id: AtomicU64,
    pub send_seq: AtomicU32,
    pub recv_seq: AtomicU32,
    pub last_pong: AtomicI64,
    pub base_flags: Flags,
    pub ctx: Ctx,
    pub cancel_fn: Ctx,
    pub parent: Arc<Connection>,
    pub(crate) resp_mu: parking_lot::Mutex<MuxClientResp>, // guards respWait + closed
    pub single_resp: AtomicBool,
    pub deadline: parking_lot::Mutex<Duration>,
    pub subroute: parking_lot::Mutex<Option<SubHandlerID>>,
    pub resp_err: parking_lot::Mutex<Option<Arc<Error>>>,
    pub client_ping_interval: Duration,
}

impl MuxClient {
// roundtrip performs a roundtrip, returning the first response.
    // This cannot be used concurrently.
    pub async fn roundtrip(&self, handler_id: HandlerID, request: Vec<u8>) -> Result<Vec<u8>> {
        self.single_resp.store(true, Ordering::SeqCst);
        let mut message = self.request_msg(handler_id, request);
        let mut ctx = self.ctx.clone();

        // Add deadline if none.
        let mut cancel: Option<Ctx> = None;
        if message.deadline_ms == 0 {
            let req_timeout = self.parent.single_request_timeout;
            message.deadline_ms = (req_timeout.as_millis()) as u32;
            let c2 = ctx.with_timeout(req_timeout); let f = c2.clone();
            ctx = c2;
            cancel = Some(f);
        }
        let (ch_tx, mut ch_rx) = mpsc::channel::<Response>(1);
        let res = match self.register_and_send(ChanTx::new(ch_tx), message) {
            Ok(()) => self.wait_for_response(&ctx, &mut ch_rx).await,
            Err(error) => Err(error),
        };
        if let Some(f) = cancel {
            f.cancel();
        }
        res
    }

// The request message of a single roundtrip.
    pub(super) fn request_msg(&self, handler_id: HandlerID, request: Vec<u8>) -> Message {
        let mut msg = Message {
            op: OP_REQUEST,
            mux_id: self.mux_id.load(Ordering::SeqCst),
            handler: handler_id,
            flags: self.base_flags | FLAG_EOF,
            payload: Some(request),
            deadline_ms: self.deadline.lock().as_millis() as u32,
            ..Default::default()
        };
        if self.subroute.lock().is_some() {
            msg.flags |= FLAG_SUBROUTE;
        }
        msg
    }

// Routes the responses to `responses` and sends the first message, in one step: a client that was closed (the
    // connection went away) answers "disconnected" and sends nothing.
    pub(super) fn register_and_send(&self, responses: ChanTx<Response>, msg: Message) -> Result<()> {
        let mut state = self.resp_mu.lock();
        if state.closed {
            return Err(err_disconnected());
        }
        state.resp_wait = Some(responses);
        self.send_locked(&mut state, msg);
        Ok(())
    }

// Waits for the response, or for the context.
    pub(super) async fn wait_for_response(&self, ctx: &Ctx, ch_rx: &mut mpsc::Receiver<Response>) -> Result<Vec<u8>> {
        // `biased`: a reply that is there counts, whatever happened to the connection after it arrived.
        tokio::select! {
            biased;
            received = ch_rx.recv() => self.single_result(received),
            _ = ctx.cancelled() => Err(ended_with(ctx)),
        }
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

// sendLocked the message. msg.Seq and msg.MuxID will be set.
    // m.respMu must be held.
    pub(crate) fn send_locked(&self, _st: &mut MuxClientResp, mut msg: Message) {
        let destination = get_byte_buffer_cap(msg.msgsize());
        msg.seq = self.send_seq.load(Ordering::SeqCst);
        msg.mux_id = self.mux_id.load(Ordering::SeqCst);
        msg.flags |= self.base_flags;
        self.send_seq.fetch_add(1, Ordering::SeqCst);

        let mut destination = encoded(&msg, destination);
        if msg.flags & FLAG_SUBROUTE != Flags(0) {
            let sub = self.subroute.lock().expect("a message with the subroute flag has a subroute");
            let hid = sub.with_handler(msg.handler);
            destination.extend_from_slice(&hid.0);
        }
        if msg.flags & FLAG_CR_CXXH3 != Flags(0) {
            let hash = xxhash_rust::xxh3::xxh3_64(&destination);
            destination.extend_from_slice(&(hash as u32).to_le_bytes());
        }
        self.parent.send_sync(&self.ctx, destination);
    }

// RequestStream will send a single payload request and stream back results.
    // The responses are buffered up to `out_capacity` (at least one).
    pub async fn request_stream(self: &Arc<Self>, handler_id: HandlerID, payload: &[u8], out_capacity: i32) -> Result<Stream> {
        let (resp_tx, resp_rx) = mpsc::channel::<Response>(out_capacity.max(1) as usize);
        self.single_resp.store(false, Ordering::SeqCst);
        self.recv_seq.store(self.send_seq.load(Ordering::SeqCst), Ordering::SeqCst); // Sync

        // Send...
        self.register_and_send(ChanTx::new(resp_tx), self.stream_connect_msg(handler_id, payload))?;

        // Space for one message and an error.
        let (response_tx, response_rx) = mpsc::channel::<Response>(1);
        let response_ch = ChanTx::new(response_tx);
        let client = self.clone();
        tokio::spawn(async move { client.handle_one_way_stream(response_ch, resp_rx).await });
        Ok(self.new_stream(response_rx))
    }

// The message that opens a stream; the caller sends no requests, so it is the end of what the caller sends.
    pub(super) fn stream_connect_msg(&self, handler_id: HandlerID, payload: &[u8]) -> Message {
        let mut msg = Message {
            op: OP_CONNECT_MUX,
            handler: handler_id,
            payload: Some(payload.to_vec()),
            deadline_ms: self.deadline.lock().as_millis() as u32,
            ..Default::default()
        };
        msg.set_zero_payload_flag();
        msg.flags |= FLAG_EOF;
        if self.subroute.lock().is_some() {
            msg.flags |= FLAG_SUBROUTE;
        }
        msg
    }

pub(super) fn new_stream(&self, responses: mpsc::Receiver<Response>) -> Stream {
        Stream {
            responses,
            ctx: self.ctx.clone(),
            mux_id: self.mux_id.load(Ordering::SeqCst),
        }
    }

// Takes the lock itself; the callers in the loop of a stream hold it already, so only tests come this way.
    #[cfg(test)]
    pub(crate) fn add_error_non_blocking_close(&self, resp_handler: &ChanTx<Response>, err: Error) {
        let mut state = self.resp_mu.lock();
        if state.closed {
            return;
        }
        self.fail_locked(&mut state, resp_handler, err);
    }

// Hands the error to the requester, tells the server to drop the mux and closes the client.
    pub(super) fn fail_locked(&self, state: &mut MuxClientResp, resp_handler: &ChanTx<Response>, err: Error) {
        let arc = Arc::new(err);
        *self.resp_err.lock() = Some(arc.clone());
        deliver_error_and_close(resp_handler, Error::msg(arc.to_string()));
        let msg = Message { op: OP_DISCONNECT_SERVER_MUX, mux_id: self.mux_id.load(Ordering::SeqCst), ..Default::default() };
        self.send_locked(state, msg);
        state.closed = true;
    }

// respHandler
    pub(crate) async fn handle_one_way_stream(self: Arc<Self>, resp_handler: ChanTx<Response>, mut resp_server: mpsc::Receiver<Response>) {
        self.handle_one_way_stream_loop(&resp_handler, &mut resp_server).await;
        // defer m.parent.deleteMux(false, m.MuxID)
        self.parent.delete_mux(false, self.mux_id.load(Ordering::SeqCst)).await;
        // defer: addErrorNonBlockingClose will close the response channel
        // - maybe async, so we shouldn't do it here.
        if self.resp_err.lock().is_none() {
            resp_handler.close();
        }
    }

pub(super) async fn handle_one_way_stream_loop(&self, resp_handler: &ChanTx<Response>, resp_server: &mut mpsc::Receiver<Response>) {
        let mut ping_timer = self.start_ping_timer();
        loop {
            tokio::select! {
                _ = self.ctx.cancelled() => {
                    self.on_stream_cancelled(resp_handler);
                    return;
                }
                resp = resp_server.recv() => {
                    let Some(resp) = resp else {
                        self.on_responses_ended(resp_handler);
                        return;
                    };
                    if !self.deliver_response(resp_handler, resp, &mut ping_timer).await {
                        return;
                    }
                }
                _ = tick_opt(&mut ping_timer) => {
                    if !self.do_ping(resp_handler) {
                        return;
                    }
                }
            }
        }
    }

// The ping ticker of a stream; None when its deadline is shorter than the ping interval.
    pub(super) fn start_ping_timer(&self) -> Option<tokio::time::Interval> {
        let deadline = *self.deadline.lock();
        if !deadline.is_zero() && deadline <= self.client_ping_interval {
            return None;
        }
        self.last_pong.store(unix_nano_now(), Ordering::SeqCst);
        Some(tokio::time::interval_at(tokio::time::Instant::now() + self.client_ping_interval, self.client_ping_interval))
    }

// Every queued response has been handed on: tells the requester why the stream is over, unless it simply ended.
    fn on_responses_ended(&self, resp_handler: &ChanTx<Response>) {
        // The stream was cancelled with the error of the server while its response was being handed over:
        // `deliver_response` left the response to the loop, whose other branch is the end of the responses.
        if self.ctx.is_cancelled() {
            self.on_stream_cancelled(resp_handler);
            return;
        }
        let lost = self.resp_mu.lock().lost.take();
        if let Some(lost) = lost {
            self.deliver_reason(resp_handler, lost);
        }
    }

// The stream is over for a reason its closed client can no longer queue: hand it to the requester directly.
    fn deliver_reason(&self, resp_handler: &ChanTx<Response>, reason: Error) {
        *self.resp_err.lock() = Some(Arc::new(Error::msg(reason.to_string())));
        deliver_error_and_close(resp_handler, reason);
    }

pub(super) fn on_stream_cancelled(&self, resp_handler: &ChanTx<Response>) {
        let error = ended_with(&self.ctx);
        if error.to_string() == StreamError::StreamEof.to_string() {
            return;
        }
        let remote = is_remote_err(&error);
        // One hold of the lock from here on: a new connection that closed the client in between would drop the report.
        let mut state = self.resp_mu.lock();
        let lost = state.lost.take();
        if state.closed && (state.cut_off || lost.is_some() || remote.is_some()) {
            // The client is closed and the stream cancelled: the server ended the mux with this error, the call was cut off
            // unfinished, or a response was lost. When this loop sees the cancellation before a queued response, the closed
            // client would drop the error and the requester would see a stream that ended well. The server needs no
            // disconnect.
            let told = remote.map(Error::from).or(lost).unwrap_or_else(|| Error::msg(error.to_string()));
            *self.resp_err.lock() = Some(Arc::new(error));
            deliver_error_and_close(resp_handler, told);
            return;
        }
        if !state.closed {
            self.fail_locked(&mut state, resp_handler, error);
        }
    }
}
