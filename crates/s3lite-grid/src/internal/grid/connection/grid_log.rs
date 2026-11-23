use s3lite_msgp as msgp;
use crate::pkg::net as xnet;
use crate::internal::grid::grid::{
    CLIENT_PING_INTERVAL, ConnDialer, DEFAULT_SINGLE_REQUEST_TIMEOUT, ERR_DISCONNECTED,
    MAX_MERGE_MESSAGES, NetConn, ended_with, get_deadline, read_all_into,
};
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU32, AtomicU64, Ordering};
use tokio_util::sync::CancellationToken;
use s3lite_ctx::Ctx;
use crate::internal::grid::handlers::{
    GridCtxError, RemoteErr, Requester, SingleHandlerFn, StreamHandler, Streamer, SubHandlerID,
    make_sub_handler_id, make_zero_sub_handler_id, new_remote_err_string,
};
use crate::internal::grid::manager::AuthFn;
use crate::internal::grid::msg::{
    ConnectReq, ConnectResp, FLAG_CR_CXXH3, FLAG_EOF, FLAG_PAYLOAD_IS_ERR, FLAG_STATELESS,
    FLAG_SUBROUTE, Flags, HandlerID, Message, MuxConnectError, OP_ACK_MUX, OP_CONNECT,
    OP_CONNECT_MUX, OP_CONNECT_RESPONSE, OP_DISCONNECT_CLIENT_MUX, OP_DISCONNECT_SERVER_MUX,
    OP_MERGED, OP_MUX_CLIENT_MSG, OP_MUX_CONNECT_ERROR, OP_MUX_SERVER_MSG, OP_PING, OP_PONG,
    OP_REQUEST, OP_RESPONSE, OP_UNBLOCK_SRV_MUX, Op, PingMsg, PongMsg, Receiver, Sender, encoded,
};
use crate::internal::grid::muxclient::{MuxClient, Response, new_mux_client};
use crate::internal::grid::muxserver::{MuxServer, new_mux_stream};
use crate::internal::grid::trace::Tracer;
use std::time::{Duration, SystemTime};
use crate::internal::{logger, pubsub};
use futures::future::BoxFuture;
use tokio::sync::mpsc;
use crate::internal::grid::errors::MuxProtoError;
use crate::internal::grid::stream::Stream;
use anyhow::anyhow;
use s3lite_types::cmd::byte_pool::{get_byte_buffer, get_byte_buffer_cap, put_byte_buffer};
use crate::internal::grid::connection::msgp;
use crate::internal::grid::panics::panic_text;
use tokio::io::AsyncWriteExt;
use crate::internal::grid::debug::{
    DEBUG_BLOCK_INBOUND_MESSAGES, DEBUG_KILL_INBOUND, DEBUG_KILL_OUTBOUND,
    DEBUG_SET_CLIENT_PING_DURATION, DEBUG_SET_CONN_PING_DURATION, DEBUG_SHUTDOWN, DebugMsg,
};
use crate::internal::grid::connection::grid_err::GridErr;
use crate::internal::grid::connection::map_of::MapOf;
use crate::internal::grid::connection::ws::ws;
use crate::internal::grid::connection::wsutil::wsutil;
use crate::internal::grid::connection::connection::Connection;
use crate::internal::grid::connection::conn_runtime::ConnRuntime;
use crate::internal::grid::connection::conn_debug::ConnDebug;
use crate::internal::grid::connection::constants::DEFAULT_OUT_QUEUE;
use crate::internal::grid::connection::connection_params::ConnectionParams;
use crate::internal::grid::connection::handler_answer::HandlerAnswer;
use crate::internal::grid::connection::debug_arg::DebugArg;

pub fn err_disconnected() -> Error {
    Error::from((*ERR_DISCONNECTED).clone())
}

pub(crate) fn grid_log_if(ctx: &Ctx, error: impl GridErr) {
    let ctx = ctx.clone();
    let ctx = &ctx;
    if let Some(cause) = error.as_err() {
        logger::log_if(ctx, "grid", cause, &[]);
    }
}

pub(crate) fn grid_log_if_not(ctx: &Ctx, error: impl GridErr, ignored: &[&str]) {
    let ctx = ctx.clone();
    let ctx = &ctx;
    if let Some(cause) = error.as_err() {
        // the ignorable errors of the socket layer exist only as text (net.ErrClosed, a closed peer)
        let texts: Vec<s3lite_errkit::ErrText> = ignored.iter().map(|text| s3lite_errkit::ErrText(text)).collect();
        logger::log_if_not(ctx, "grid", Some(cause), &s3lite_errkit::as_matchers(&texts));
    }
}

pub(crate) fn grid_log_once_if(ctx: &Ctx, error: impl GridErr, id: &str) {
    let ctx = ctx.clone();
    let ctx = &ctx;
    if let Some(cause) = error.as_err() {
        logger::log_once_if(ctx, "grid", cause, id, &[]);
    }
}

// newConnection will create an unconnected connection to a remote.
pub(crate) fn new_connection(params: ConnectionParams) -> Arc<Connection> {
    let (out_tx, out_rx) = mpsc::channel::<Vec<u8>>(DEFAULT_OUT_QUEUE);
    let mut connection = Connection {
        remote_host: params.remote.clone(),
        local: params.local.clone(),
        id: params.id,
        ctx: params.ctx.clone(),
        outgoing: MapOf::new_map_of_presized(1000),
        in_stream: MapOf::new_map_of_presized(1000),
        out_queue_tx: out_tx,
        out_queue_rx: tokio::sync::Mutex::new(out_rx),
        side: ws::STATE_SERVER_SIDE,
        dial: params.dialer.clone(),
        auth_fn: params.auth_fn.clone(),
        handlers: params.handlers.clone(),
        block_connect: params.block_connect.clone(),
        incoming_bytes: None,
        outgoing_bytes: None,
        trace: None,
        base_flags: Flags(0),
        single_request_timeout: params.single_request_timeout.unwrap_or(DEFAULT_SINGLE_REQUEST_TIMEOUT),
        conn_mu: parking_lot::Mutex::new(ConnDebug::new()),
        runtime: ConnRuntime::default(),
    };
    connection.configure(&params);
    start_connection(connection, &params)
}

// A byte counter that also reports to `outer`.
pub(super) fn counting_hook(outer: Option<Arc<dyn Fn(i64) + Send + Sync>>, own: Arc<AtomicI64>) -> Arc<dyn Fn(i64) + Send + Sync> {
    Arc::new(move |n: i64| {
        if let Some(f) = &outer {
            f(n);
        }
        own.fetch_add(n, Ordering::SeqCst);
    })
}

pub(super) fn is_secure_host(host: &str) -> bool {
    host.starts_with("https://") || host.starts_with("wss://")
}

// Shares the connection and, on the side that dials, starts connecting once connects are allowed.
fn start_connection(connection: Connection, params: &ConnectionParams) -> Arc<Connection> {
    let should_connect = connection.should_connect();
    let shared = Arc::new_cyclic(move |w| {
        let mut connection = connection;
        connection.runtime.me = w.clone();
        connection
    });
    if should_connect {
        let c2 = shared.clone();
        let block_connect = params.block_connect.clone();
        tokio::spawn(async move {
            wait_until_true(block_connect).await;
            c2.connect().await;
        });
    }
    shared
}

// Waits until the watched value is true, or its sender is gone; returns at once without a receiver.
pub(super) async fn wait_until_true(receiver: Option<tokio::sync::watch::Receiver<bool>>) {
    let Some(mut receiver) = receiver else {
        return;
    };
    while !*receiver.borrow() {
        if receiver.changed().await.is_err() {
            break;
        }
    }
}

// The payload buffer of `msg` when it is big enough for `sz` bytes, else a fresh one (the old one is recycled).
pub(super) fn payload_buffer(msg: &mut Message, size: usize) -> Vec<u8> {
    match msg.payload.take() {
        Some(buffer) if buffer.capacity() >= size => return buffer,
        Some(buffer) => put_byte_buffer(buffer),
        None => {}
    }
    let mut buffer = get_byte_buffer_cap(size);
    buffer.truncate(0);
    buffer
}

// Marshals msg, plus the checksum the connection asked for, into a fresh frame buffer.
pub(super) fn encode_frame(msg: &Message) -> Vec<u8> {
    let destination = get_byte_buffer_cap(msg.msgsize());
    let mut destination = encoded(msg, destination);
    if msg.flags & FLAG_CR_CXXH3 != Flags(0) {
        let hash = xxhash_rust::xxh3::xxh3_64(&destination);
        destination.extend_from_slice(&(hash as u32).to_le_bytes());
    }
    destination
}

pub(crate) fn unix_nano_now() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|elapsed| elapsed.as_nanos() as i64).unwrap_or(0)
}

// Drops the messages queued for a connection that is being reset, so blocked senders can proceed.
pub(super) async fn drain_out_queue(connection: Arc<Connection>, stop: CancellationToken) {
    while !stop.is_cancelled() {
        if connection.out_queue_tx.capacity() > 100 {
            // Queue is not full, wait a bit.
            tokio::time::sleep(Duration::from_millis(1)).await;
            continue;
        }
        let Ok(mut receiver) = connection.out_queue_rx.try_lock() else {
            tokio::time::sleep(Duration::from_millis(1)).await;
            continue;
        };
        tokio::select! {
            received = receiver.recv() => {
                if let Some(item) = received {
                    put_byte_buffer(item);
                }
            }
            _ = stop.cancelled() => {
                return;
            }
        }
    }
}

// Logs a failed read of the websocket, unless the peer merely went away.
pub(super) fn log_read_error(ctx: &Ctx, err: &Error) {
    // The peer went away between two frames (Go: io.EOF, ignored by gridLogIfNot); tokio's read_exact
    // reports it as UnexpectedEof ("early eof").
    let closed = err.chain().any(|cause| {
        s3lite_errkit::find::<_, std::io::Error>(&cause)
            .is_some_and(|io| wsutil::is_eof(io) || io.kind() == std::io::ErrorKind::UnexpectedEof)
    });
    if !closed && !xnet::is_network_or_host_down(err, true) {
        grid_log_if_not(ctx, anyhow!("ws read: {err}"), &["use of closed network connection", "EOF"]);
    }
}

pub(super) fn log_unless_net_down(ctx: &Ctx, what: &str, err: &Error) {
    if !xnet::is_network_or_host_down(err, true) {
        grid_log_if(ctx, anyhow!("{what}: {err}"));
    }
}

async fn run_single_handler(ctx: &Ctx, handler: SingleHandlerFn, payload: Vec<u8>) -> HandlerAnswer {
    let call = move || std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handler(payload)));
    // the blocking task is never aborted and a panic of the handler is caught inside it
    let joined = tokio::task::spawn_blocking(call).await.expect("the blocking task of a handler runs to its end");
    let rec = match joined {
        Ok(res) => return res,
        Err(rec) => panic_text(rec.as_ref()),
    };
    let err = new_remote_err_string(&format!("handleMessages: panic recovered: {rec}"));
    if let Some(failure) = &err {
        grid_log_if(ctx, anyhow::Error::new(failure.clone()));
    }
    (None, err)
}

// Fills the ping frame with a fresh ping payload and marshals it.
pub(super) fn marshal_ping_frame(ping_frame: &mut Message) -> Vec<u8> {
    let mut payload = ping_frame.payload.take().unwrap_or_default();
    payload.truncate(0);
    ping_frame.payload = Some(encoded(&PingMsg { time: SystemTime::now() }, payload));
    let mut buffer = get_byte_buffer();
    buffer.truncate(0);
    encoded(&*ping_frame, buffer)
}

pub(super) fn invalid_handler_text(message: &Message, sub_id: &Option<SubHandlerID>) -> String {
    match sub_id {
        Some(sub) => format!("Invalid Handler for type: {}", sub.string()),
        None => format!("Invalid Handler for type: {}", message.handler),
    }
}

// Runs a single-shot request on the blocking pool and queues the response, unless its deadline passed meanwhile.
pub(super) async fn answer_request(connection: Arc<Connection>, ctx: Ctx, mut message: Message, handler: SingleHandlerFn) {
    let start = tokio::time::Instant::now();
    let payload = message.payload.take().unwrap_or_default();
    let (bytes, error) = run_single_handler(&ctx, handler, payload).await;

    if connection.deadline_exceeded(&message, start) {
        // No need to return result
        if let Some(bytes) = bytes {
            put_byte_buffer(bytes);
        }
        return;
    }
    grid_log_if(&ctx, connection.queue_msg(single_response(&message, bytes, error), None).await);
}

fn single_response(request: &Message, payload: Option<Vec<u8>>, error: Option<RemoteErr>) -> Message {
    let mut response = Message { mux_id: request.mux_id, seq: request.seq, op: OP_RESPONSE, flags: FLAG_EOF, ..Default::default() };
    if let Some(error) = error {
        response.flags |= FLAG_PAYLOAD_IS_ERR;
        response.payload = Some(error.0.into_bytes());
    } else {
        response.payload = payload;
        response.set_zero_payload_flag();
    }
    response
}

// The Duration among the debug arguments; zero when absent.
pub(super) fn duration_arg(args: &[DebugArg]) -> Duration {
    match args.first() {
        Some(DebugArg::Duration(duration)) => *duration,
        _ => Duration::ZERO,
    }
}
