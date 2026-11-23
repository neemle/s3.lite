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
use crate::internal::grid::muxclient::mux_client_resp::MuxClientResp;
use crate::internal::grid::muxclient::mux_client::MuxClient;
use crate::internal::grid::muxclient::response::Response;

// Optional ticker: pending forever when None (nil channel).
pub(crate) async fn tick_opt(interval: &mut Option<tokio::time::Interval>) {
    match interval {
        Some(interval) => {
            interval.tick().await;
        }
        None => futures::future::pending::<()>().await,
    }
}

pub fn new_mux_client(ctx: Ctx, mux_id: u64, parent: Arc<Connection>) -> Arc<MuxClient> {
    let ctx = ctx.child();
    let cancel_fn = ctx.clone();
    let cpi = parent.conn_mu.lock().client_ping_interval;
    Arc::new(MuxClient {
        mux_id: AtomicU64::new(mux_id),
        send_seq: AtomicU32::new(0),
        recv_seq: AtomicU32::new(0),
        last_pong: AtomicI64::new(unix_nano_now()),
        base_flags: parent.base_flags,
        ctx,
        cancel_fn,
        resp_mu: parking_lot::Mutex::new(MuxClientResp { resp_wait: None, closed: false }),
        single_resp: AtomicBool::new(false),
        deadline: parking_lot::Mutex::new(Duration::ZERO),
        subroute: parking_lot::Mutex::new(None),
        resp_err: parking_lot::Mutex::new(None),
        client_ping_interval: cpi,
        parent,
    })
}

// Delivers the error to the requester without blocking, then closes its channel.
pub(super) fn deliver_error_and_close(resp_handler: &ChanTx<Response>, send_err: Error) {
    match resp_handler.try_send(Response { err: Some(send_err), msg: None }) {
        Ok(()) => {
            resp_handler.close();
        }
        Err(error) => {
            let rh = resp_handler.clone();
            tokio::spawn(async move {
                let _ = rh.send(error).await;
                rh.close();
            });
        }
    }
}
