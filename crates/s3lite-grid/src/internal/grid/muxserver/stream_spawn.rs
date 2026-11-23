use parking_lot::Mutex as PMutex;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use crate::internal::grid::connection::{Connection, grid_log_if};
use crate::internal::grid::handlers::{RemoteErr, StreamHandler};
use crate::internal::grid::msg::{FLAG_EOF, FLAG_PAYLOAD_IS_ERR, Flags, Message, OP_ACK_MUX, OP_MUX_SERVER_MSG, PongMsg};
use std::sync::Arc;
use std::time::Duration;
use std::sync::atomic::{AtomicI64, Ordering};
use tokio::sync::mpsc;
use crate::internal::grid::panics::panic_text;
use anyhow::anyhow;
use crate::internal::grid::muxserver::mux_server::MuxServer;
use crate::internal::grid::muxserver::ack_gate::AckGate;

pub(crate) fn new_mux_stream(ctx: &Ctx, msg: Message, connection: Arc<Connection>, handler: StreamHandler) -> Arc<MuxServer> {
    let ctx = stream_ctx(ctx, &msg);
    let (send_tx, send_rx) = mpsc::channel::<Vec<u8>>(1); // send := make(chan []byte)
    let outbound_cap = handler.out_capacity.max(1);
    let (ob_tx, ob_rx) = mpsc::channel::<()>(outbound_cap as usize);

    let server = Arc::new(stream_server(&msg, &ctx, &connection, ob_tx.clone()));
    // Acknowledge Mux created.
    // Send async.
    let ack = AckGate::new(); // sync.WaitGroup (done after ack sent)
    spawn_ack(&server, &ack);
    // Fill outbound block.
    // Each token represents a message that can be sent to the client without blocking.
    // The client will refill the tokens as they confirm delivery of the messages.
    for _ in 0..outbound_cap {
        let _ = ob_tx.try_send(());
    }

    // Handler goroutine.
    let handler_err = spawn_handler(&server, &ack, msg.clone(), handler, send_tx);
    // Response sender goroutine...
    spawn_response_sender(&server, &ack, send_rx, handler_err, ob_rx);

    // Remote aliveness check if needed.
    if msg.deadline_ms == 0 || msg.deadline_ms as u128 > (4 * connection.conn_mu.lock().client_ping_interval.as_millis()) as u128 {
        spawn_alive_check(&server, &ack);
    }
    server
}

// The context of a stream handler: the deadline of the request.
fn stream_ctx(ctx: &Ctx, msg: &Message) -> Ctx {
    if msg.deadline_ms > 0 {
        let deadline = Duration::from_millis(msg.deadline_ms as u64);
        ctx.with_timeout(deadline)
    } else {
        ctx.child()
    }
}

fn stream_server(msg: &Message, ctx: &Ctx, connection: &Arc<Connection>, ob_tx: mpsc::Sender<()>) -> MuxServer {
    MuxServer {
        id: msg.mux_id,
        recv_seq: PMutex::new(msg.seq + 1),
        send_seq: PMutex::new(msg.seq),
        ctx: ctx.clone(),
        cancel: ctx.clone(),
        parent: connection.clone(),
        out_block: PMutex::new(Some(ob_tx)),
        last_ping: AtomicI64::new(Timestamp::now().timestamp()),
        base_flags: connection.base_flags,
        client_ping_interval: connection.conn_mu.lock().client_ping_interval,
        resp: None,
        send_mu: tokio::sync::Mutex::new(()),
    }
}

fn spawn_ack(server: &Arc<MuxServer>, ack: &AckGate) {
    let (server, ack) = (server.clone(), ack.clone());
    tokio::spawn(async move {
        let mut msg = Message::default();
        msg.op = OP_ACK_MUX;
        msg.flags = server.base_flags;
        msg.mux_id = server.id;
        server.send(msg);
        ack.open();
    });
}

// Runs the handler; the returned cell receives its error.
fn spawn_handler(
    server: &Arc<MuxServer>,
    ack: &AckGate,
    msg: Message,
    handler: StreamHandler,
    send: mpsc::Sender<Vec<u8>>,
) -> Arc<PMutex<Option<RemoteErr>>> {
    let handler_err: Arc<PMutex<Option<RemoteErr>>> = Arc::new(PMutex::new(None)); // atomic.Pointer[RemoteErr]
    let (server, ack, stored) = (server.clone(), ack.clone(), handler_err.clone());
    tokio::spawn(async move {
        ack.wait().await;
        // defer xioutil.SafeClose(send): the handler gets a clone and this task keeps the original until the
        // handler's error is stored, so the response sender (which wakes up when `send` closes) sees it.
        let error = server.handle_requests(msg, send.clone(), handler).await;
        if let Some(error) = error {
            *stored.lock() = Some(error);
        }
        drop(send);
    });
    handler_err
}

fn spawn_response_sender(
    server: &Arc<MuxServer>,
    ack: &AckGate,
    send_rx: mpsc::Receiver<Vec<u8>>,
    handler_err: Arc<PMutex<Option<RemoteErr>>>,
    ob_rx: mpsc::Receiver<()>,
) {
    let (server, ack) = (server.clone(), ack.clone());
    tokio::spawn(async move {
        ack.wait().await;
        // defer m.parent.deleteMux(true, m.ID)
        server.send_responses(send_rx, handler_err, ob_rx).await;
        server.parent.delete_mux(true, server.id).await;
    });
}

fn spawn_alive_check(server: &Arc<MuxServer>, ack: &AckGate) {
    let (server, ack) = (server.clone(), ack.clone());
    tokio::spawn(async move {
        ack.wait().await;
        server.check_remote_alive().await;
    });
}
