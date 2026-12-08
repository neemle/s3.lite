use crate::internal::grid::connection::into_err::IntoErr;
use crate::internal::grid::grid::{
    ConnDialer, get_deadline,
};
use crate::prelude::Result;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use s3lite_ctx::Ctx;
use crate::internal::grid::handlers::{
    GridCtxError, Requester, Streamer,
    make_sub_handler_id,
};
use crate::internal::grid::manager::AuthFn;
use crate::internal::grid::msg::{
    FLAG_CR_CXXH3, Flags, HandlerID,
};
use crate::internal::grid::muxclient::{MuxClient, new_mux_client};
use crate::internal::grid::muxserver::MuxServer;
use crate::internal::grid::trace::Tracer;
use std::time::Duration;
use tokio::sync::mpsc;
use crate::internal::grid::errors::MuxProtoError;
use crate::internal::grid::stream::Stream;
use anyhow::anyhow;
use crate::internal::grid::connection::grid_log::{counting_hook, err_disconnected, is_secure_host};
use crate::internal::grid::connection::MapOf;
use crate::internal::grid::connection::ws;
use crate::internal::grid::connection::ConnRuntime;
use crate::internal::grid::connection::ConnDebug;
use crate::internal::grid::connection::Subroute;
use crate::internal::grid::connection::STATE_CONNECTED;
use crate::internal::grid::connection::ConnectionParams;

// A Connection is a remote connection.
// There is no distinction externally whether the connection was initiated from
// this server or from the remote.
pub struct Connection {
    // Non-atomic
    pub remote_host: String,
    pub local: String,

    // ID of this connection instance.
    pub id: uuid::Uuid,

    // Context for the server.
    pub ctx: Ctx,

    // Active mux connections.
    pub outgoing: MapOf<u64, Arc<MuxClient>>,

    // Incoming streams
    pub in_stream: MapOf<u64, Arc<MuxServer>>,

    // outQueue is the output queue
    pub out_queue_tx: mpsc::Sender<Vec<u8>>,
    pub out_queue_rx: tokio::sync::Mutex<mpsc::Receiver<Vec<u8>>>,

    // Client or serverside.
    pub side: ws::State,

    // Dialer for outgoing connections.
    pub dial: ConnDialer,
    pub auth_fn: AuthFn,

    pub handlers: Arc<parking_lot::RwLock<super::super::handlers::Handlers>>,

    // clientPingInterval / connPingInterval / debug*Conn / blockMessages live under connMu (see connDebug).
    pub block_connect: Option<tokio::sync::watch::Receiver<bool>>,

    pub incoming_bytes: Option<Arc<dyn Fn(i64) + Send + Sync>>, // Record incoming bytes.
    pub outgoing_bytes: Option<Arc<dyn Fn(i64) + Send + Sync>>, // Record outgoing bytes.
    pub trace: Option<Arc<Tracer>>,                            // tracer for this connection.
    pub base_flags: Flags,
    // Deadline of a single (non streaming) request whose context has none (ManagerOptions::SingleRequestTimeout).
    pub single_request_timeout: Duration,

    pub(crate) conn_mu: parking_lot::Mutex<ConnDebug>,

    // Counters and synchronization state, all idle in a new connection. Like the fields of a reference
    // embedded struct their names are promoted: c.state is c.runtime.state (see the Deref impl).
    pub runtime: ConnRuntime,
}

impl std::ops::Deref for Connection {
    type Target = ConnRuntime;
    fn deref(&self) -> &ConnRuntime {
        &self.runtime
    }
}

#[async_trait::async_trait]
impl Requester for Connection {
    async fn request(&self, ctx: Ctx, handler_id: HandlerID, req: &[u8]) -> Result<Vec<u8>> {
        self.arc().request(ctx, handler_id, req).await
    }
}

#[async_trait::async_trait]
impl Streamer for Connection {
    async fn new_stream(&self, ctx: Ctx, handler_id: HandlerID, payload: &[u8]) -> Result<Stream> {
        self.arc().new_stream(ctx, handler_id, payload).await
    }
}

impl std::fmt::Display for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.string())
    }
}

impl Connection {
// String returns a string representation of the connection.
    pub fn string(&self) -> String {
        format!("{}->{}", self.local, self.remote_host)
    }

pub fn arc(&self) -> Arc<Connection> {
        self.me.upgrade().expect("connection dropped")
    }
}

impl Connection {
// Sets up what the parameters decide: stats hooks, checksums, tracing and the side of the connection.
    pub(super) fn configure(&mut self, params: &ConnectionParams) {

        // Record per connection stats.
        self.outgoing_bytes = Some(counting_hook(params.outgoing_bytes.clone(), self.out_bytes.clone()));
        self.incoming_bytes = Some(counting_hook(params.incoming_bytes.clone(), self.in_bytes.clone()));
        if !is_secure_host(&params.remote) {
            self.base_flags |= FLAG_CR_CXXH3;
        }
        if !is_secure_host(&params.local) {
            self.base_flags |= FLAG_CR_CXXH3;
        }
        if let Some(publisher) = &params.publisher {
            self.trace_requests(publisher.clone());
        }
        if self.should_connect() {
            self.side = ws::STATE_CLIENT_SIDE;
        }
    }
}

impl Connection {
// Subroute returns a static subroute for the connection.
    pub fn subroute(self: &Arc<Self>, text: &str) -> Option<Subroute> {
        Some(Subroute {
            connection: self.clone(),
            route: text.to_string(),
            sub_id: make_sub_handler_id(HandlerID(0), text),
            trace: self.trace.as_ref().map(|tracer| Tracer::subroute(tracer, text)),
        })
    }
}

impl Connection {
// newMuxClient returns a mux client for manual use.
    pub fn new_mux_client(self: &Arc<Self>, ctx: Ctx) -> Result<Arc<MuxClient>> {
        let client = new_mux_client(ctx.clone(), self.next_id.fetch_add(1, Ordering::SeqCst) + 1, self.clone());
        if let Some(dl) = ctx.deadline() {
            let deadline = get_deadline(dl.saturating_duration_since(tokio::time::Instant::now()));
            *client.deadline.lock() = deadline;
            if deadline == Duration::ZERO {
                client.cancel_fn.cancel_with_cause(Some(GridCtxError::DeadlineExceeded.to_string().into_err()));
                return Err(anyhow!("context deadline exceeded"));
            }
        }
        // The ids count up from 1 and never repeat (they would take 2^64 calls to wrap).
        self.outgoing.insert(client.mux_id.load(Ordering::SeqCst), client.clone());
        Ok(client)
    }
}

impl Connection {
// Request allows to do a single remote request.
    // 'req' will not be used after the call and caller can reuse.
    // If no deadline is set on ctx, a 1-minute deadline will be added.
    pub(crate) async fn request(self: &Arc<Self>, ctx: Ctx, handler_id: HandlerID, req: &[u8]) -> Result<Vec<u8>> {
        if !handler_id.valid() {
            return Err(MuxProtoError::UnknownHandler.to_string().into_err());
        }
        if self.state() != STATE_CONNECTED {
            return Err(err_disconnected());
        }
        // Create mux client and call.
        let client = self.new_mux_client(ctx.clone())?;
        let res = client.trace_roundtrip(&ctx, self.trace.clone(), handler_id, req.to_vec()).await;
        // defer
        client.cancel_fn.cancel_with_cause(Some(GridCtxError::Canceled.to_string().into_err()));
        self.outgoing.delete(&client.mux_id.load(Ordering::SeqCst));
        res
    }
}

impl Connection {
// NewStream creates a new stream.
    // Initial payload can be reused by the caller.
    pub async fn new_stream(self: &Arc<Self>, ctx: Ctx, handler_id: HandlerID, payload: &[u8]) -> Result<Stream> {
        if !handler_id.valid() {
            return Err(MuxProtoError::UnknownHandler.to_string().into_err());
        }
        if self.state() != STATE_CONNECTED {
            return Err(err_disconnected());
        }
        let handler = self.handlers.read().streams[handler_id.0 as usize].clone();
        let Some(handler) = handler else { return Err(MuxProtoError::UnknownHandler.to_string().into_err()) };

        let cl = self.new_mux_client(ctx)?;

        cl.request_stream(handler_id, payload, handler.out_capacity).await
    }
}
