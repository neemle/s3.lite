//! The HTTP half of the peer REST server (the grid half is registered in `registerPeerRESTHandlers`): the calls that
//! stream or run long (speed tests, replication MRF) as axum handlers under
//! `/minio/peer/<version>/<method>`.
use super::super::rest_kit::{PeerErr, RestReq, empty_reply, gob_bytes, gob_reply, keepalive_response, named, receiver_body};
use crate::cmd::copy_n_end;
use crate::cmd::peer_rest_server::part_01_peer_block_on::PeerRESTServer;
use crate::cmd::storage_rest_server::storage_request_validate;
use s3lite_ports::hubs::iam::CredentialLookup;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_rpc_proto::cmd::{
    AuthTokenError, PEER_RESTURL, PEER_REST_ACCESS_KEY, PEER_REST_BUCKET, PEER_REST_CONCURRENT,
    PEER_REST_DURATION, PEER_REST_ENABLE_MULTIPART, PEER_REST_ENABLE_SHA256,
    PEER_REST_METHOD_COMMIT_BINARY, PEER_REST_METHOD_DEV_NULL, PEER_REST_METHOD_DRIVE_SPEED_TEST,
    PEER_REST_METHOD_GET_REPLICATION_MRF, PEER_REST_METHOD_HEALTH, PEER_REST_METHOD_NETPERF,
    PEER_REST_METHOD_SPEED_TEST, PEER_REST_METHOD_VERIFY_BINARY, PEER_REST_PREFIX,
    PEER_REST_RELEASE_INFO, PEER_REST_SHA256_SUM, PEER_REST_SIZE, PEER_REST_STORAGE_CLASS,
    PEER_REST_VERSION_PREFIX,
};
use s3lite_services::cmd::{
    AuthPorts, ClusterDiagnostics, ClusterMetricStreams, GLOBAL_NET_PERF_MIN_DURATION,
    PeerRESTClientRoot, ReplicationBacklog, ReplicationSlots, SpeedTestOpts, SpeedTestResult,
    SrDepsPorts, drive_speed_test, mrf, netperf, peers_log_if, self_speed_test,
};
use s3lite_types::domain::types::typed_errors::PeerError;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::domain::kernel::units;
use crate::admin_types;
use anyhow::anyhow;
use std::sync::Arc;
use std::time::Duration;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use futures::future::{BoxFuture, FutureExt};
use http::StatusCode;
use s3lite_rpc_client::gob;
use s3lite_time::Timestamp;
use std::sync::atomic::Ordering;

/// In-place update failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub(crate) enum UpdateError {
    #[error("s3.lite in-place updates are disabled; use a package, image, or orchestrator upgrade")]
    InplaceDisabled,
}

type Reply = std::result::Result<Response, PeerErr>;
type Handler = fn(Arc<PeerRESTServer>, RestReq) -> BoxFuture<'static, Reply>;

/// `std::io::Write` into a buffer that a task drains between two writes.
#[derive(Clone, Default)]
pub(crate) struct MrfBuffer(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for MrfBuffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl MrfBuffer {
    pub(crate) fn take(&self) -> Vec<u8> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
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

impl PeerRESTServer {
    /// Authenticates the request: a valid token of the root credentials and a time within the skew.
    fn valid(&self, rest_request: &RestReq) -> std::result::Result<(), PeerErr> {
        storage_request_validate(&self.app.iam, rest_request.header("authorization"), rest_request.header("x-minio-time"))?;
        Ok(())
    }

    async fn health(self: Arc<Self>, rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        Ok(empty_reply())
    }

    /// The calls of an in-place binary update (verify and commit): s3.lite has none, so every node that asks is refused.
    async fn in_place_update(self: Arc<Self>, rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        Err(UpdateError::InplaceDisabled.into())
    }

    async fn speed_test(self: Arc<Self>, rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        if self.app.infra.object_layer().is_none() {
            return Err(PeerError::ServerNotInitialized.into());
        }
        let (user_identity, uok) = self.app.iam.iam_sys.get_user(&rest_request.ctx, &rest_request.form(PEER_REST_ACCESS_KEY)).await;
        if !uok {
            return Err(AuthTokenError::Authentication.into());
        }
        let options = SpeedTestOpts {
            object_size: rest_request.form(PEER_REST_SIZE).parse::<isize>().unwrap_or((64 * units::MIB) as isize),
            concurrency: rest_request.form(PEER_REST_CONCURRENT).parse::<isize>().unwrap_or(32),
            duration: s3lite_time::parse_signed_duration(&rest_request.form(PEER_REST_DURATION)).map_or(Duration::from_secs(10), |duration| duration.to_std()),
            storage_class: rest_request.form(PEER_REST_STORAGE_CLASS),
            bucket_name: rest_request.form(PEER_REST_BUCKET),
            enable_sha256: rest_request.form(PEER_REST_ENABLE_SHA256) == "true",
            enable_multipart: rest_request.form(PEER_REST_ENABLE_MULTIPART) == "true",
            creds: user_identity.credentials.clone(),
            ..Default::default()
        };
        let (app, ctx) = (self.app, rest_request.ctx.clone());
        let work = async move {
            let result = self_speed_test(app, &ctx, options).await.unwrap_or_else(failed_speed_test);
            Ok(gob_bytes(&result))
        };
        Ok(keepalive_response(work.boxed(), rest_request.ctx.clone(), None).await)
    }

    async fn drive_speed_test(self: Arc<Self>, rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        if self.app.infra.object_layer().is_none() {
            return Err(PeerError::ServerNotInitialized.into());
        }
        let options = admin_types::DriveSpeedTestOpts {
            serial: rest_request.form("serial") == "true",
            block_size: rest_request.form("blocksize").parse::<u64>().unwrap_or((4 * units::MIB) as u64),
            file_size: rest_request.form("filesize").parse::<u64>().unwrap_or((1 * units::GIB) as u64),
            ..Default::default()
        };
        let (app, ctx) = (self.app, rest_request.ctx.clone());
        let work = async move { Ok(gob_bytes(&drive_speed_test(app, &ctx, options).await)) };
        Ok(keepalive_response(work.boxed(), rest_request.ctx.clone(), None).await)
    }

    async fn get_replication_mrf(self: Arc<Self>, rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        let bucket_name = rest_request.form(PEER_REST_BUCKET);
        let pool = self.app.repl.pool().await.expect("the replication pool is set once by the boot, with a value");
        let mrf = pool.get_mrf(&rest_request.ctx, &bucket_name).await.expect("the backlog of a pool loads, an unreadable file is an empty backlog");
        let (sender, receiver) = tokio::sync::mpsc::channel::<bytes::Bytes>(8);
        tokio::spawn(encode_mrf_entries(mrf, sender));
        Ok(Response::new(receiver_body(receiver)))
    }

    async fn dev_null(self: Arc<Self>, mut rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        self.app.infra.net_perf_rx.open_connection();
        let _defer = scopeguard::guard((), |_| self.app.infra.net_perf_rx.disconnect());
        let connect_time = Timestamp::now();
        let (mut sink, mut body) = (tokio::io::sink(), rest_request.body_reader());
        loop {
            let (n, error) = copy_n_end(&mut sink, &mut body, 128 * units::KIB as i64).await;
            self.app.infra.net_perf_rx.rx.fetch_add(n as u64, Ordering::SeqCst);
            let Some(error) = error else { continue };
            if is_unstable_disconnect(&error, connect_time.elapsed()) {
                peers_log_if(&rest_request.ctx, Some(&error), &[]);
            }
            return Ok(empty_reply());
        }
    }

    async fn net_speed_test(self: Arc<Self>, rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        let duration = speed_test_duration(&rest_request.form(PEER_REST_DURATION));
        let result = netperf(self.app, &rest_request.ctx, Duration::from_secs(duration.as_secs_f64().round() as u64)).await;
        Ok(gob_reply(&result))
    }
}

/// Method suffix, the query keys the call requires, trace name and handler of every HTTP call.
const ROUTES: [(&str, &[&str], &str, Handler); 8] = [
    (PEER_REST_METHOD_HEALTH, &[], "peer.Health", |server, request| server.health(request).boxed()),
    (PEER_REST_METHOD_VERIFY_BINARY, &[PEER_RESTURL, PEER_REST_SHA256_SUM, PEER_REST_RELEASE_INFO], "peer.VerifyBinary", |server, request| server.in_place_update(request).boxed()),
    (PEER_REST_METHOD_COMMIT_BINARY, &[], "peer.CommitBinary", |server, request| server.in_place_update(request).boxed()),
    (PEER_REST_METHOD_GET_REPLICATION_MRF, &[PEER_REST_BUCKET], "peer.GetReplicationMRF", |server, request| server.get_replication_mrf(request).boxed()),
    (PEER_REST_METHOD_SPEED_TEST, &[], "peer.SpeedTest", |server, request| server.speed_test(request).boxed()),
    (PEER_REST_METHOD_DRIVE_SPEED_TEST, &[], "peer.DriveSpeedTest", |server, request| server.drive_speed_test(request).boxed()),
    (PEER_REST_METHOD_NETPERF, &[], "peer.Netperf", |server, request| server.net_speed_test(request).boxed()),
    (PEER_REST_METHOD_DEV_NULL, &[], "peer.DevNull", |server, request| server.dev_null(request).boxed()),
];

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
