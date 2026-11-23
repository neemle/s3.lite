use crate::internal::grid::handlers;
use crate::internal::grid::connection::{
    Connection, ConnectionParams, grid_log_if, grid_log_once_if, new_connection, ws,
    wsutil,
};
use crate::internal::grid::grid::{NetConn, ValidateTokenFn};
use crate::internal::grid::msg::{ConnectResp, Message, OP_CONNECT_RESPONSE};
use crate::internal::grid::panics::panic_text;
use crate::internal::grid::wshandshake::WsHandshakeError;
use s3lite_ctx::Ctx;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use futures::future::BoxFuture;
use crate::internal::grid::manager::HttpRequest;
use crate::internal::grid::manager::HttpResponse;
use crate::internal::grid::manager::HttpHandlerFunc;
use crate::internal::grid::manager::AuthReqFn;
use crate::internal::grid::manager::upgrade_manager::{mark_local_host, upgrade_http};
use crate::internal::grid::manager::ManagerOptions;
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
}
