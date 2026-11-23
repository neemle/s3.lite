use crate::cmd::*;
use crate::prelude::*;
use crate::internal::jwt as xjwt;
use crate::pkg::net as xnet;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use s3lite_ctx::Ctx;
use crate::internal::{config, grid, logger};
use crate::admin_types;
use std::pin::Pin;
use std::task::Poll;
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};
use tokio_util::sync::CancellationToken;
use std::collections::HashMap;
use futures::future::{BoxFuture, FutureExt};
use crate::cmd::rest_kit::{RestReq, StorageErr, bytes_reply, empty_reply, keepalive_response, named};
use axum::body::Body;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use chrono::{TimeZone, Utc};
use futures::TryStreamExt;
use http::{Method, StatusCode};
use crate::cmd::storage_rest_server::constants::{DEFAULT_SKEW_TIME, ROUTES};
use crate::cmd::storage_rest_server::storage_rest_server::StorageRESTServer;
use crate::cmd::storage_rest_server::drive_error_report::DriveErrorReport;
use crate::cmd::storage_rest_server::grid_resp::GridResp;
use crate::cmd::storage_rest_server::grid_registration::GridRegistration;
use crate::cmd::storage_rest_server::drive_starter::DriveStarter;
use crate::cmd::storage_rest_server::storage_http::StorageHttp;

// validateStorageRequestToken will validate the token against the provided audience.
pub(crate) fn validate_storage_request_token(iam: &IamState, token: &str) -> Result<()> {
    let mut claims = xjwt::new_standard_claims();
    if let Err(_) = xjwt::parse_with_standard_claims(token, &mut claims, Some(iam.active_cred.read().secret_key.as_bytes())) {
        return Err(AuthTokenError::Authentication.into());
    }

    let owner = claims.access_key == iam.active_cred.read().access_key || claims.standard_claims.subject == iam.active_cred.read().access_key;
    if !owner {
        return Err(AuthTokenError::Authentication.into());
    }

    Ok(())
}

// Go strconv.ParseBool
pub(crate) fn strconv_parse_bool(text: &str) -> Result<bool> {
    match text {
        "1" | "t" | "T" | "TRUE" | "true" | "True" => Ok(true),
        "0" | "f" | "F" | "FALSE" | "false" | "False" => Ok(false),
        _ => Err(anyhow::anyhow!("strconv.ParseBool: parsing {:?}: invalid syntax", text)),
    }
}

// A single function to write certain errors to be fatal
// or informative based on the `exit` flag, please look
// at each implementation of error for added hints.
//
// FIXME: This is an unusual function but serves its purpose for
// now, need to revisit the overall erroring structure here.
// Do not like it :-(
pub(crate) fn log_fatal_errs(err: &anyhow::Error, endpoint: &Endpoint, exit: bool) {
    DriveErrorReport { error: err, endpoint, exit }.log();
}

// gridSingle adapts an async `(Box<Req>) -> (resp, err)` storage handler to the synchronous grid
// SingleHandler callback (the grid dispatcher is sync, so the future is driven with block_on).
pub(crate) fn grid_single<Req, Resp, R, F>(f: F) -> Arc<dyn Fn(&mut Req) -> (Resp, Option<grid::RemoteErr>) + Send + Sync>
where
    Req: Default,
    R: GridResp<Resp>,
    F: Fn(Box<Req>) -> BoxFuture<'static, (R, Option<grid::RemoteErr>)> + Send + Sync + 'static,
{
    Arc::new(move |request_slot: &mut Req| {
        let request = Box::new(std::mem::take(request_slot));
        let (response, error) = s3lite_rt::block_on(f(request));
        (response.into_grid_resp(), error)
    })
}

// gridStream adapts an async `(ctx, Box<Payload>, Sender<Box<Resp>>) -> err` storage handler to the grid
// no-input stream callback (forwards the boxed responses onto the unboxed grid channel).
pub(crate) fn grid_stream<Payload, Resp, F>(f: F) -> Arc<dyn Fn(grid::Ctx, Payload, mpsc::Sender<Resp>) -> BoxFuture<'static, Option<grid::RemoteErr>> + Send + Sync>
where
    Payload: Send + 'static,
    Resp: Send + 'static,
    F: Fn(grid::Ctx, Box<Payload>, mpsc::Sender<Box<Resp>>) -> BoxFuture<'static, Option<grid::RemoteErr>> + Send + Sync + 'static,
{
    Arc::new(move |ctx: grid::Ctx, payload: Payload, out: mpsc::Sender<Resp>| {
        let (sender, receiver) = mpsc::channel::<Box<Resp>>(1);
        let handled = f(ctx, Box::new(payload), sender);
        Box::pin(async move {
            let forwarder = tokio::spawn(forward_responses(receiver, out));
            let result = handled.await;
            let _ = forwarder.await;
            result
        })
    })
}

/// Moves the boxed responses of a handler onto the unboxed grid channel until either end closes.
async fn forward_responses<Resp: Send + 'static>(mut receiver: mpsc::Receiver<Box<Resp>>, out: mpsc::Sender<Resp>) {
    while let Some(response) = receiver.recv().await {
        if out.send(*response).await.is_err() {
            break;
        }
    }
}

// registerStorageRESTHandlers - register storage rpc router.
/// Registers the grid calls of the local drives and returns the router of their HTTP calls.
pub(crate) fn register_storage_rest_handlers(app: &'static AppState, endpoint_server_pools: EndpointServerPools, manager: &grid::Manager) -> axum::Router {
    let drives: &Arc<LocalDrives> = &app.infra.drives;
    let host = RootXlStorageHost::of(app);
    let sys_dirs = app.host_ports().node.sys_dirs();
    let mut servers = HashMap::new();

    drives.reset(&endpoint_server_pools.iter().map(|pool| (pool.set_count, pool.drives_per_set)).collect::<Vec<_>>());
    let local_endpoints = endpoint_server_pools.iter().flat_map(|pool| pool.endpoints.iter()).filter(|endpoint| endpoint.is_local);
    for endpoint in local_endpoints {
        let server = Arc::new(StorageRESTServer { endpoint: endpoint.clone(), drives: drives.clone(), meta: app.host_ports().node.meta_prefix(), app });
        servers.insert(path_join(&[STORAGE_REST_PREFIX, endpoint.path.as_str()]), server.clone());
        GridRegistration { manager, server }.register_all();
        DriveStarter { endpoint: endpoint.clone(), drives: drives.clone(), host, sys_dirs: sys_dirs.clone() }.start_with_retries();
    }
    storage_http_router(StorageHttp { servers })
}

/// The authentication of a storage REST request: a valid token of the root credentials and a time within the skew.
pub(crate) fn storage_request_validate(iam: &IamState, authorization: &str, peer_time: &str) -> Result<()> {
    let Some(token) = bearer_token(authorization) else {
        return Err(AuthTokenError::NoAuthToken.into());
    };
    validate_storage_request_token(iam, &token)?;
    let Ok(remote_nanos) = peer_time.parse::<i64>() else {
        return Err(AuthTokenError::MalformedAuth.into());
    };
    let skew = Utc.timestamp_nanos(remote_nanos).signed_duration_since(*utc_now()).abs();
    if skew.to_std().unwrap_or(Duration::MAX) > DEFAULT_SKEW_TIME {
        return Err(AuthTokenError::SkewedAuthTime.into());
    }
    Ok(())
}

pub(super) fn validate_headers(iam: &IamState, rest_request: &RestReq) -> Result<()> {
    storage_request_validate(iam, rest_request.header("authorization"), rest_request.header("x-minio-time"))
}

async fn storage_dispatch(State(routes): State<Arc<StorageHttp>>, req: axum::extract::Request) -> Response {
    let path = percent_encoding::percent_decode_str(req.uri().path()).decode_utf8_lossy().into_owned();
    let Some((server, call)) = routes.resolve(&path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some((_, _, name, handler)) = ROUTES.iter().find(|(route_method, suffix, _, _)| route_method == req.method() && *suffix == call) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let reply = handler(server.clone(), RestReq::new(req)).await;
    named(name, reply.unwrap_or_else(IntoResponse::into_response))
}

/// Logs the failure of a read stream, unless the client that read it is gone. Returns whether it was logged.
pub(crate) fn log_stream_error(ctx: &Ctx, stream_error: &std::io::Error) -> bool {
    let err = anyhow::Error::new(std::io::Error::new(stream_error.kind(), stream_error.to_string()));
    // do not need to log disconnected clients
    let disconnected = xnet::is_network_or_host_down(&err, true);
    if !disconnected {
        storage_log_if(ctx, &err, &[]);
    }
    !disconnected
}

/// The router of the storage REST calls of this node's drives.
pub(crate) fn storage_http_router(routes: StorageHttp) -> axum::Router {
    let path = format!("{STORAGE_REST_PREFIX}/{{*rest}}");
    axum::Router::new().route(&path, axum::routing::any(storage_dispatch)).with_state(Arc::new(routes))
}
