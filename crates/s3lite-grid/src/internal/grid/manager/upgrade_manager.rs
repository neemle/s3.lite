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
use crate::internal::grid::manager::manager::Manager;
use crate::internal::grid::manager::manager_options::ManagerOptions;
use crate::internal::grid::manager::manager_setup::ManagerSetup;

// ws.UpgradeHTTP(req, w): validates the opening handshake like gobwas does, answers 101 and returns the connection.
// On a rejected handshake the error is a wsHandshakeError carrying the status (and headers) gobwas replies with.
pub(crate) async fn upgrade_http(request: &HttpRequest) -> Result<NetConn> {
    let accept = ws_server_handshake(&request.method, request.proto_major, request.proto_minor, &request.host, &request.header).map_err(Error::new)?;
    let up = request.upgrade.lock().take();
    match up {
        Some(f) => f(ws_server_response_headers(&accept)).await,
        None => Err(anyhow!("grid: the server cannot upgrade this connection")),
    }
}

fn manager_setup(options: &ManagerOptions) -> Result<ManagerSetup> {
    let Some(auth_token) = options.auth_token.clone() else { return Err(anyhow!("grid: AuthToken not set")) };
    let Some(dialer) = options.dialer.clone() else { return Err(anyhow!("grid: Dialer not set")) };
    let Some(auth_fn) = options.auth_fn.clone() else { return Err(anyhow!("grid: AuthFn not set")) };
    Ok(ManagerSetup { auth_token, dialer, auth_fn })
}

// NewManager creates a new grid manager
pub fn new_manager(ctx: Ctx, options: ManagerOptions) -> Result<Arc<Manager>> {
    let setup = manager_setup(&options)?;
    let mut manager = Manager {
        id: uuid::Uuid::new_v4(),
        targets: HashMap::with_capacity(options.hosts.len()),
        local: options.local.clone(),
        auth_token: setup.auth_token.clone(),
        route_path: options.route_path.clone(),
        handlers: Arc::new(parking_lot::RwLock::new(handlers::Handlers::default())),
    };
    manager.handlers.write().init();
    manager.connect_peers(&ctx, &options, &setup)?;

    Ok(Arc::new(manager))
}

pub(super) fn mark_local_host(found: &mut bool) -> Result<()> {
    if *found {
        return Err(anyhow!("grid: local host found multiple times"));
    }
    *found = true;
    Ok(())
}
