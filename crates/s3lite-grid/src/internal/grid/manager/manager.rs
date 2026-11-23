use crate::internal::grid::handlers;
use crate::internal::grid::connection::{
    Connection, ConnectionParams, DebugArg, grid_log_if, grid_log_once_if, new_connection, ws,
    wsutil,
};
use crate::internal::grid::grid::{ConnDialer, NetConn, ValidateTokenFn};
use crate::internal::grid::msg::{ConnectReq, ConnectResp, HandlerID, Message, OP_CONNECT, OP_CONNECT_RESPONSE};
use crate::internal::grid::panics::panic_text;
use crate::internal::grid::wshandshake::{WsHandshakeError, ws_server_handshake, ws_server_response_headers};
use s3lite_ctx::Ctx;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use crate::internal::pubsub;
use futures::future::BoxFuture;
use crate::internal::grid::debug::DebugMsg;
use crate::internal::grid::errors::MuxProtoError;
use crate::internal::grid::handlers::{SingleHandlerFn, StreamHandler, make_sub_handler_id, make_zero_sub_handler_id};
use crate::internal::grid::manager::http_request::HttpRequest;
use crate::internal::grid::manager::http_response::HttpResponse;
use crate::internal::grid::manager::http_handler_func::HttpHandlerFunc;
use crate::internal::grid::manager::auth_req_fn::AuthReqFn;
use crate::internal::grid::manager::upgrade_manager::{mark_local_host, upgrade_http};
use crate::internal::grid::manager::manager_options::ManagerOptions;
use crate::internal::grid::manager::manager_setup::ManagerSetup;

// Manager will contain all the connections to the grid.
// It also handles incoming requests and routes them to the appropriate connection.
pub struct Manager {
    // ID is an instance ID, that will change whenever the server restarts.
    // This allows remotes to keep track of whether state is preserved.
    pub id: uuid::Uuid,

    // Immutable after creation, so no locks.
    pub targets: HashMap<String, Arc<Connection>>,

    // serverside handlers.
    pub handlers: Arc<parking_lot::RwLock<handlers::Handlers>>,

    // local host name.
    pub local: String,

    // authToken is a function that will validate a token.
    pub auth_token: ValidateTokenFn,

    // routePath indicates the dial route path
    pub route_path: String,
}

impl Manager {
// Creates the connection to every host of the grid but the local one, which must be in the list once.
    pub(super) fn connect_peers(&mut self, ctx: &Ctx, options: &ManagerOptions, setup: &ManagerSetup) -> Result<()> {
        let mut found = false;
        for host in &options.hosts {
            if *host == options.local {
                mark_local_host(&mut found)?;
                // No connection to local.
                continue;
            }
            let parameters = self.peer_params(ctx, options, setup, host);
            self.targets.insert(host.clone(), new_connection(parameters));
        }
        if !found {
            return Err(anyhow!("grid: local host ({}) not found in cluster setup", options.local));
        }
        Ok(())
    }

fn peer_params(&self, ctx: &Ctx, options: &ManagerOptions, setup: &ManagerSetup, host: &str) -> ConnectionParams {
        ConnectionParams {
            ctx: ctx.clone(),
            id: self.id,
            local: options.local.clone(),
            remote: host.to_string(),
            handlers: self.handlers.clone(),
            block_connect: options.block_connect.clone(),
            publisher: options.trace_to.clone(),
            incoming_bytes: options.incoming.clone(),
            outgoing_bytes: options.outgoing.clone(),
            dialer: setup.dialer.clone(),
            auth_fn: setup.auth_fn.clone(),
            single_request_timeout: options.single_request_timeout,
        }
    }
}

impl Manager {
// Handler returns a handler that can be used to serve grid requests.
    // This should be connected on RoutePath to the main server.
    pub fn handler(self: &Arc<Self>, auth_req: AuthReqFn) -> HttpHandlerFunc {
        let manager = self.clone();
        Arc::new(move |request: HttpRequest| {
            Box::pin(manager.clone().handle_http_recovering(request, auth_req.clone())) as BoxFuture<'static, HttpResponse>
        })
    }

// handleHTTP, answering a panic with a 500.
    async fn handle_http_recovering(self: Arc<Self>, request: HttpRequest, auth_req: AuthReqFn) -> HttpResponse {
        use futures::FutureExt;
        // defer func() { ... recover() ... }()
        let result = std::panic::AssertUnwindSafe(self.handle_http(request, auth_req)).catch_unwind().await;
        match result {
            Ok(response) => response,
            Err(rec) => {
                // debug.PrintStack()
                let error = anyhow!("grid: panic: {}\n", panic_text(rec.as_ref()));
                grid_log_if(&Ctx::background(), error);
                HttpResponse::status(500)
            }
        }
    }

// body of the http.HandlerFunc returned by Handler
    pub(super) async fn handle_http(self: &Arc<Self>, request: HttpRequest, auth_req: AuthReqFn) -> HttpResponse {
        let ctx = request.ctx.clone();
        if let Err(error) = auth_req(&request) {
            grid_log_once_if(&ctx, anyhow!("auth {}: {}", request.remote_addr, error), &request.remote_addr);
            return HttpResponse::status(403);
        }
        let connection = match upgrade_http(&request).await {
            Ok(value) => value,
            Err(error) => {
                // gobwas answers a rejected handshake itself (405, 400 or 426 with Sec-WebSocket-Version); anything
                // else (the connection could not be taken over) is the handler's http.StatusUpgradeRequired.
                return match s3lite_errkit::find::<_, WsHandshakeError>(&error) {
                    Some(error) => HttpResponse { status: error.status, header: error.header.clone() },
                    None => HttpResponse::status(426), // http.StatusUpgradeRequired
                };
            }
        };
        self.incoming_conn(ctx, connection, request.remote_addr.clone()).await;
        HttpResponse::status(101)
    }

// will write an OpConnectResponse message to the remote and log it once locally.
    pub(super) async fn write_err(&self, ctx: &Ctx, remote_addr: &str, connection: &mut NetConn, err: Option<Error>) {
        let Some(err) = err else { return };
        if err.chain().any(|cause| s3lite_errkit::find::<_, std::io::Error>(&cause).is_some_and(|io| wsutil::is_eof(io) || io.kind() == std::io::ErrorKind::UnexpectedEof)) {
            return;
        }
        grid_log_once_if(ctx, &err, remote_addr);
        let response = ConnectResp { id: *self.id.as_bytes(), accepted: false, rejected_reason: err.to_string() };
        if let Ok(bytes) = response.marshal_msg(Vec::new()) {
            let msg = Message { op: OP_CONNECT_RESPONSE, payload: Some(bytes), ..Default::default() };
            if let Ok(bytes) = msg.marshal_msg(Vec::new()) {
                let _ = wsutil::write_message(connection, ws::STATE_SERVER_SIDE, ws::OP_BINARY, bytes).await;
            }
        }
    }

// IncomingConn will handle an incoming connection.
    // This should be called with the incoming connection after accept.
    // Auth is handled internally, as well as disconnecting any connections from the same host.
    // (remoteAddr is conn.RemoteAddr().String() in Go.)
    pub(crate) async fn incoming_conn(self: &Arc<Self>, ctx: Ctx, connection: NetConn, remote_addr: String) {
        // We manage our own deadlines.
        // TODO(port): deadlineconn::Unwrap -- grid::NetConn is an async stream that is never a (sync) DeadlineConn wrapper.
        let mut connection = connection;
        // defer conn.Close() => dropped on return

        let (remote, c_req) = match self.read_connect(&mut connection).await {
            Ok(value) => value,
            Err(error) => {
                self.write_err(&ctx, &remote_addr, &mut connection, Some(error)).await;
                return;
            }
        };
        let result = remote.handle_incoming(ctx.clone(), &mut connection, c_req).await;
        self.write_err(&ctx, &remote_addr, &mut connection, result.err()).await;
    }

// Reads the connect request of an incoming connection and checks who sends it.
    async fn read_connect(&self, conn: &mut NetConn) -> Result<(Arc<Connection>, ConnectReq)> {
        let (msg, _) = wsutil::read_client_data(conn).await.map_err(|error| anyhow!("reading connect: {error}"))?;

        let mut message_ = Message::default();
        message_.parse(&msg).map_err(|error| anyhow!("error parsing grid connect: {error}"))?;
        if message_.op != OP_CONNECT {
            return Err(anyhow!("unexpected connect op: {}", message_.op));
        }
        let mut c_req = ConnectReq::default();
        let payload = message_.payload.as_deref().unwrap_or(&[]);
        c_req.unmarshal_msg(payload).map_err(|error| anyhow!("error parsing connectReq: {error}"))?;
        let Some(remote) = self.targets.get(&c_req.host).cloned() else {
            return Err(anyhow!("unknown incoming host: {}", c_req.host));
        };
        let diff = match SystemTime::now().duration_since(c_req.time) {
            Ok(value) => value,
            Err(error) => error.duration(),
        };
        if diff > Duration::from_mins(5) {
            return Err(anyhow!("time difference too large between servers: {diff:?}"));
        }
        (self.auth_token)(&c_req.token).map_err(|error| anyhow!("auth token: {error}"))?;
        Ok((remote, c_req))
    }
}

impl Manager {
// Connection will return the connection for the specified host.
    // If the host does not exist nil will be returned.
    pub fn connection(&self, host: &str) -> Option<Arc<Connection>> {
        self.targets.get(host).cloned()
    }

// RegisterSingleHandler will register a stateless handler that serves
    // []byte -> ([]byte, error) requests.
    // subroutes are joined with "/" to a single subroute.
    pub fn register_single_handler(&self, id: HandlerID, handler: SingleHandlerFn, subroute: &[&str]) -> Result<()> {
        if !id.valid() {
            return Err(anyhow::Error::new(MuxProtoError::UnknownHandler));
        }
        let route = subroute.join("/");

        let mut hs = self.handlers.write();
        if subroute.is_empty() {
            if hs.has_any(id) && !id.is_test_handler() {
                return Err(anyhow!("handler {}: {}", id.string(), MuxProtoError::HandlerAlreadyExists));
            }

            hs.single[id.0 as usize] = Some(handler);
            return Ok(());
        }
        let sub_id = make_sub_handler_id(id, &route);
        if hs.has_subhandler(sub_id) && !id.is_test_handler() {
            return Err(anyhow!("handler {}, subroute:{}: {}", id.string(), route, MuxProtoError::HandlerAlreadyExists));
        }
        hs.sub_single.insert(sub_id, handler.clone());
        // Copy so clients can also pick it up for other subpaths.
        hs.sub_single.insert(make_zero_sub_handler_id(id), handler);
        Ok(())
    }

/*
    // RegisterStateless will register a stateless handler that serves
    // []byte -> stream of ([]byte, error) requests.
    func (m *Manager) RegisterStateless(id HandlerID, h StatelessHandler) error {
        if !id.valid() {
            return ErrUnknownHandler
        }
        if m.handlers.hasAny(id) && !id.isTestHandler() {
            return ErrHandlerAlreadyExists
        }

        m.handlers.stateless[id] = &h
        return nil
    }
    */

    // RegisterStreamingHandler will register a stateless handler that serves
    // two-way streaming requests.
    pub fn register_streaming_handler(&self, id: HandlerID, handler: StreamHandler) -> Result<()> {
        if !id.valid() {
            return Err(anyhow::Error::new(MuxProtoError::UnknownHandler));
        }
        let mut hs = self.handlers.write();
        if handler.subroute == "" {
            if hs.has_any(id) && !id.is_test_handler() {
                return Err(anyhow::Error::new(MuxProtoError::HandlerAlreadyExists));
            }
            hs.streams[id.0 as usize] = Some(Arc::new(handler));
            return Ok(());
        }
        let sub_id = make_sub_handler_id(id, &handler.subroute);
        if hs.has_subhandler(sub_id) && !id.is_test_handler() {
            return Err(anyhow::Error::new(MuxProtoError::HandlerAlreadyExists));
        }
        let handler = Arc::new(handler);
        hs.sub_streams.insert(sub_id, handler.clone());
        // Copy so clients can also pick it up for other subpaths.
        hs.sub_streams.insert(make_zero_sub_handler_id(id), handler);
        Ok(())
    }

// HostName returns the name of the local host.
    pub fn host_name(&self) -> String {
        self.local.clone()
    }

// Targets returns the names of all remote targets.
    pub fn targets(&self) -> Vec<String> {
        let mut res = vec![];
        for k in self.targets.keys() {
            res.push(k.clone());
        }
        res
    }

// debugMsg should *only* be used by tests.
    //
    //lint:ignore U1000 This is used by tests.
    pub fn debug_msg(&self, message: DebugMsg, args: &[DebugArg]) {
        for target in self.targets.values() {
            target.debug_msg(message, args);
        }
    }

// ConnStats returns the connection statistics for all connections.
    pub fn conn_stats(&self) -> crate::admin_types::RPCMetrics {
        let mut res = crate::admin_types::RPCMetrics::default();
        for target in self.targets.values() {
            let stats = target.stats();
            res.merge(&stats);
        }
        res
    }
}
