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
use crate::internal::grid::connection::grid_log::err_disconnected;
use crate::internal::grid::connection::connection::Connection;
use crate::internal::grid::connection::constants::STATE_CONNECTED;

// Subroute is a connection subroute that can be used to route to a specific handler with the same handler ID.
pub struct Subroute {
    pub connection: Arc<Connection>, // embedded *Connection
    pub trace: Option<Arc<Tracer>>,
    pub route: String,
    pub sub_id: SubHandlerID,
}

impl std::ops::Deref for Subroute {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        &self.connection
    }
}

impl Subroute {
// Subroute adds a subroute to the subroute.
    // The subroutes are combined with '/'.
    pub fn subroute(&self, text: &str) -> Subroute {
        let route = [self.route.as_str(), text].join("/");
        Subroute {
            connection: self.connection.clone(),
            sub_id: make_sub_handler_id(HandlerID(0), &route),
            trace: self.trace.as_ref().map(|tracer| Tracer::subroute(tracer, &route)),
            route,
        }
    }
}

impl Subroute {
// newMuxClient returns a mux client for manual use.
    pub fn new_mux_client(&self, ctx: Ctx) -> Result<Arc<MuxClient>> {
        let cl = self.connection.new_mux_client(ctx)?;
        *cl.subroute.lock() = Some(self.sub_id);
        Ok(cl)
    }
}

impl Subroute {
// Request allows to do a single remote request.
    // 'req' will not be used after the call and caller can reuse.
    // If no deadline is set on ctx, a 1-minute deadline will be added.
    pub(crate) async fn request(&self, ctx: Ctx, handler_id: HandlerID, req: &[u8]) -> Result<Vec<u8>> {
        if !handler_id.valid() {
            return Err(MuxProtoError::UnknownHandler.to_string().into_err());
        }
        if self.state() != STATE_CONNECTED {
            return Err(err_disconnected());
        }
        // Create mux client and call.
        let client = self.new_mux_client(ctx.clone())?;
        *client.subroute.lock() = Some(self.sub_id);
        let res = client.trace_roundtrip(&ctx, self.trace.clone(), handler_id, req.to_vec()).await;
        client.cancel_fn.cancel_with_cause(Some(GridCtxError::Canceled.to_string().into_err()));
        self.outgoing.delete(&client.mux_id.load(Ordering::SeqCst));
        res
    }
}

#[async_trait::async_trait]
impl Requester for Subroute {
    async fn request(&self, ctx: Ctx, handler_id: HandlerID, req: &[u8]) -> Result<Vec<u8>> {
        Subroute::request(self, ctx, handler_id, req).await
    }
}

impl Subroute {
// NewStream creates a new stream.
    // Initial payload can be reused by the caller.
    pub async fn new_stream(&self, ctx: Ctx, handler_id: HandlerID, payload: &[u8]) -> Result<Stream> {
        if !handler_id.valid() {
            return Err(MuxProtoError::UnknownHandler.to_string().into_err());
        }
        if self.state() != STATE_CONNECTED {
            return Err(err_disconnected());
        }
        let handler = self.handlers.read().sub_streams.get(&make_zero_sub_handler_id(handler_id)).cloned();
        let Some(handler) = handler else {
            return Err(MuxProtoError::UnknownHandler.to_string().into_err());
        };

        let cl = self.new_mux_client(ctx)?;
        *cl.subroute.lock() = Some(self.sub_id);

        cl.request_stream(handler_id, payload, handler.out_capacity).await
    }
}

#[async_trait::async_trait]
impl Streamer for Subroute {
    async fn new_stream(&self, ctx: Ctx, handler_id: HandlerID, payload: &[u8]) -> Result<Stream> {
        Subroute::new_stream(self, ctx, handler_id, payload).await
    }
}
