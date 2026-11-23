use crate::cmd::*;
use crate::prelude::*;
use crate::internal::{grid, logger};
use s3lite_ctx::Ctx;
use crate::admin_types;
use s3lite_time::Timestamp;
use crate::cmd::metacache::Metacache;
use s3lite_services::cmd::get_local_background_heal_status;
use tokio::sync::mpsc;
use s3lite_kernel::domain::kernel::gojson;
use crate::admin_types::logger::log;
use crate::internal::bucket::bandwidth;
use futures::FutureExt;
use crate::cmd::rest_kit::{
    PeerErr, RestReq, empty_reply, gob_bytes, gob_reply, keepalive_response, named, receiver_body,
};
use crate::domain::kernel::units;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use futures::future::{BoxFuture, FutureExt};
use http::StatusCode;
use s3lite_rpc_client::gob;
use std::sync::atomic::Ordering;
use crate::cmd::peer_rest_server::peer_rest_server::PeerRESTServer;
use crate::cmd::peer_rest_server::peer_reply::PeerReply;
use crate::cmd::peer_rest_server::peer_registration::PeerRegistration;
use crate::cmd::peer_rest_server::mrf_buffer::MrfBuffer;
use crate::cmd::peer_rest_server::constants::ROUTES;

// Go stdlib errors: Is
 // encoding/gob

 // encoding/json










 // github.com/klauspost/compress/zstd










// Grid handlers are sync closures in the Rust grid port while the handlers below are async;
// bridge with block_in_place + block_on (same approach as lock-rest-server).
// TODO(port): revisit once grid handlers can be async.
pub(super) fn peer_block_on<F: std::future::Future>(f: F) -> F::Output {
    s3lite_rt::block_on(f)
}

/// The answer of a call: its payload, or the default payload and the error of its work.
pub(crate) fn reply<T: Default>(result: Result<T>) -> PeerReply<T> {
    match result {
        Ok(payload) => (payload, None),
        Err(error) => (T::default(), grid::new_remote_err(Some(&error))),
    }
}

/// The answer of a call that carries no payload: the error of its work, if any.
pub(crate) fn no_payload<T>(result: Result<T>) -> PeerReply<grid::NoPayload> {
    reply(result.map(|_| grid::NoPayload::default()))
}

/// A parameter of the call that it cannot go without.
pub(crate) fn required_value(parameters: &grid::MSS, key: &str, missing: &str) -> Result<String> {
    Some(parameters.get_value(key)).filter(|value| !value.is_empty()).ok_or_else(|| anyhow!("{missing}"))
}

// STREAMS
// Set an output capacity of 100 for consoleLog and listenRPC
// There is another buffer that will buffer events.

/// Reads the tier configuration again; a failure is logged, the old configuration stays.
pub(crate) async fn reload_tier_config(tiers: &TiersState, obj_api: &dyn ObjectLayer) {
    if let Err(err) = tiers.tier_config_mgr.reload(&Ctx::background(), obj_api).await {
        peers_log_if(&Ctx::background(), Some(&anyhow!("Failed to reload remote tier config {}", err)), &[]);
    }
}

// The faulty drives of this node that still have calls waiting, by endpoint. A faulty drive fails its disk info with
// FaultyDisk and carries no info then, so the waiting calls are read from the drive itself.
pub(crate) async fn waiting_drives_node(infra: &InfraState) -> HashMap<String, admin_types::DiskMetrics> {
    let mut waiting = HashMap::new();
    for drive in infra.drives.snapshot().iter().flatten() {
        let faulty = matches!(drive.disk_info(&GLOBAL_CONTEXT, DiskInfoOptions::default()).await, Err(error) if s3lite_errkit::has(&error, &StorageError::FaultyDisk));
        let total_waiting = drive.waiting_calls();
        if faulty && total_waiting >= 1 {
            waiting.insert(drive.endpoint().string(), admin_types::DiskMetrics { total_waiting, ..Default::default() });
        }
    }
    waiting
}

/// The pooled object layer behind the object layer: the only one a server boots with.
pub(super) fn pools_of(object_api: &Arc<dyn ObjectLayer>) -> &dyn PoolAdministrationHandle {
    pool_administration(object_api.as_ref()).expect("the object layer of a server is the pooled one")
}

/// Sends a console log entry as a line of JSON when the mask asks for it; false once the peer is gone.
async fn send_log_line(entry: &log::Info, mask: isize, buffer: &mut Vec<u8>, out: &mpsc::Sender<grid::Bytes>) -> bool {
    if !entry.send_log("", admin_types::LogMask(mask as _)) {
        return true;
    }
    buffer.clear();
    // enc.Encode appends a trailing newline
    serde_json::to_writer(&mut *buffer, entry).expect("a log entry encodes as JSON");
    buffer.push(b'\n');
    out.send(grid::new_bytes_with_copy_of(Some(buffer))).await.is_ok()
}

/// Streams the entries of a console log subscription to a peer until the context ends, the peer stops reading or the
/// subscription ends.
pub(crate) async fn stream_console_log(ctx: &grid::Ctx, mask: isize, mut entries: mpsc::Receiver<log::Info>, out: &mpsc::Sender<grid::Bytes>) -> Option<grid::RemoteErr> {
    let mut buffer: Vec<u8> = Vec::new();
    loop {
        tokio::select! {
            entry = entries.recv() => {
                let Some(entry) = entry else {
                    return grid::new_remote_err_string("console log channel closed");
                };
                // A peer that does not read keeps the send waiting: the end of the call must not wait for it.
                let sent = tokio::select! {
                    sent = send_log_line(&entry, mask, &mut buffer, out) => sent,
                    _ = ctx.cancelled() => return grid::new_remote_err(Some(&anyhow!("context canceled"))),
                };
                if !sent {
                    return None;
                }
            }
            _ = ctx.cancelled() => {
                return grid::new_remote_err(Some(&anyhow!("context canceled")));
            }
        }
    }
}

// registerPeerRESTHandlers - register peer rest router.
/// Registers the grid calls of the peer server and returns the router of its HTTP calls.
pub(crate) fn register_peer_rest_handlers(app: &'static AppState, manager: &grid::Manager) -> axum::Router {
    let server = Arc::new(PeerRESTServer::of(app));
    PeerRegistration { server: server.clone(), manager }.register_all();
    peer_http_router(server)
}

/// The result of a speed test that could not run: it carries the reason.
pub(crate) fn failed_speed_test(failure: anyhow::Error) -> SpeedTestResult {
    SpeedTestResult { error: failure.to_string(), ..Default::default() }
}

/// How long a network speed test of a peer runs: what it asks for, ten seconds when it asks for nothing or for a duration
/// that cannot be read.
pub(crate) fn speed_test_duration(requested: &str) -> Duration {
    match s3lite_time::parse_signed_duration(requested) {
        Ok(duration) if duration.as_secs_f64() != 0.0 => duration.to_std(),
        _ => Duration::from_secs(10),
    }
}

/// A disconnection before globalNetPerfMinDuration (with a margin of error of 1 sec) means the network is not stable:
/// logging it helps in debugging network issues. A body that ended normally is not a disconnection.
pub(crate) fn is_unstable_disconnect(error: &anyhow::Error, connected_for: Duration) -> bool {
    !s3lite_errkit::is_stream_end(error) && connected_for < (GLOBAL_NET_PERF_MIN_DURATION - Duration::from_secs(1))
}

/// Encodes the entries of the MRF backlog as gob and feeds the chunks to the body of the reply. One encoder serves the
/// whole stream: it sends every type definition once.
pub(crate) async fn encode_mrf_entries(mut mrf: tokio::sync::mpsc::Receiver<admin_types::ReplicationMRF>, sender: tokio::sync::mpsc::Sender<bytes::Bytes>) {
    let buffer = MrfBuffer::default();
    let mut encoder = gob::new_encoder(buffer.clone());
    while let Some(entry) = mrf.recv().await {
        encoder.encode_value(&entry).expect("a replication MRF entry encodes as gob into a buffer");
        if sender.send(buffer.take().into()).await.is_err() {
            return;
        }
    }
}

async fn peer_dispatch(State(server): State<Arc<PeerRESTServer>>, req: axum::extract::Request) -> Response {
    let call = req.uri().path().strip_prefix(&format!("{PEER_REST_PREFIX}{PEER_REST_VERSION_PREFIX}")).map(str::to_string);
    let route = call.and_then(|call| ROUTES.iter().find(|(suffix, ..)| *suffix == call));
    let Some((_, keys, name, handler)) = route.filter(|_| req.method() == http::Method::POST) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let request = RestReq::new(req);
    if !keys.iter().all(|k| request.has_form(k)) {
        return StatusCode::NOT_FOUND.into_response();
    }
    named(name, handler(server, request).await.unwrap_or_else(IntoResponse::into_response))
}

/// The router of the HTTP calls of the peer REST server.
pub(crate) fn peer_http_router(server: Arc<PeerRESTServer>) -> axum::Router {
    let path = format!("{PEER_REST_PREFIX}/{{*rest}}");
    axum::Router::new().route(&path, axum::routing::any(peer_dispatch)).with_state(server)
}
