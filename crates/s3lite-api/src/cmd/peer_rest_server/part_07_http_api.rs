//! The HTTP half of the peer REST server (the grid half is registered in `registerPeerRESTHandlers`): the calls that
//! stream or run long (binary update, profiling, speed tests, replication MRF) as axum handlers under
//! `/minio/peer/<version>/<method>`.
use super::super::rest_kit::{self, PeerErr, RestReq, empty_reply, gob_reply, keepalive_response, named};
use super::super::*;
use super::*;
use crate::domain::kernel::units;
use crate::admin_types;
use crate::prelude::*;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use futures::future::{BoxFuture, FutureExt};
use http::StatusCode;
use s3lite_ctx::Ctx;
use s3lite_rpc_client::gob;
use s3lite_time::Timestamp;
use s3lite_urlkit as url;
use std::sync::atomic::Ordering;
use tokio::io::AsyncReadExt;

type Reply = std::result::Result<Response, PeerErr>;
type Handler = fn(Arc<PeerRESTServer>, RestReq) -> BoxFuture<'static, Reply>;

/// A blocking `Read` over a request body, for the code that stages a binary from a reader.
struct SyncBody(rest_kit::req::BodyReader);

impl std::io::Read for SyncBody {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        s3lite_rt::block_on(self.0.read(buffer))
    }
}

/// `std::io::Write` into a buffer that a task drains between two writes.
#[derive(Clone, Default)]
struct SharedBuf(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for SharedBuf {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl SharedBuf {
    fn take(&self) -> Vec<u8> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
}

fn gob_bytes<T: serde::Serialize>(v: &T) -> Result<Vec<u8>> {
    let mut buffer = Vec::new();
    gob::new_encoder(&mut buffer).encode_value(v)?;
    Ok(buffer)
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

    async fn verify_binary(self: Arc<Self>, mut rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        if self.app.rt.inplace_update_disabled.load(Ordering::SeqCst) {
            return Err(UpdateError::InplaceDisabled.into());
        }
        if rest_request.content_length() < 0 {
            return Err(RequestError::InvalidArgument.into());
        }
        let u = url::parse_text(&rest_request.form(PEER_RESTURL))?;
        let sha256_sum = hex::decode(rest_request.form(PEER_REST_SHA256_SUM))?;
        let release_info = rest_request.form(PEER_REST_RELEASE_INFO);
        let lr_time = release_info_to_release_time(&release_info)?;
        if lr_time.saturating_duration_since(*self.app.life.current_release_time.read()) <= Duration::ZERO {
            return Err(anyhow!("server is running the latest version: {}", VERSION).into());
        }
        let zr = zstd::stream::read::Decoder::new(SyncBody(rest_request.body_reader()))?;
        verify_binary(self.app, &u, (&sha256_sum, &release_info), get_srv_mode(&self.app.rt), zr).await?;
        Ok(empty_reply())
    }

    async fn commit_binary(self: Arc<Self>, rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        if self.app.rt.inplace_update_disabled.load(Ordering::SeqCst) {
            return Err(UpdateError::InplaceDisabled.into());
        }
        commit_binary(self.app)?;
        Ok(empty_reply())
    }

    async fn start_profiling(self: Arc<Self>, rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        let profiler_names = rest_request.form(PEER_REST_PROFILER);
        let profiles: Vec<&str> = profiler_names.split(',').collect();
        let _guard = self.app.tele.profiler_mu.lock();
        let mut running = self.app.tele.profiler.lock();
        // Stop profiler of all types if already running
        for p in &profiles {
            if let Some(v) = running.remove(*p) {
                let _ = v.stop();
            }
        }
        for profiler in profiles {
            running.insert(profiler.to_string(), start_profiler(profiler)?);
        }
        Ok(empty_reply())
    }

    async fn download_profiling_data(self: Arc<Self>, rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        Ok(gob_reply(&get_profile_data(&self.app.tele)?)?)
    }

    async fn speed_test(self: Arc<Self>, rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        if self.app.infra.object_layer().is_none() {
            return Err(PeerError::ServerNotInitialized.into());
        }
        let (u, uok) = self.app.iam.iam_sys.get_user(&rest_request.ctx, &rest_request.form(PEER_REST_ACCESS_KEY)).await;
        if !uok {
            return Err(AuthTokenError::Authentication.into());
        }
        let options = SpeedTestOpts {
            object_size: rest_request.form(PEER_REST_SIZE).parse::<isize>().unwrap_or((64 * units::MIB) as isize),
            concurrency: rest_request.form(PEER_REST_CONCURRENT).parse::<isize>().unwrap_or(32),
            duration: s3lite_time::parse_signed_duration(&rest_request.form(PEER_REST_DURATION)).map_or(Duration::from_secs(10), |d| d.to_std()),
            storage_class: rest_request.form(PEER_REST_STORAGE_CLASS),
            bucket_name: rest_request.form(PEER_REST_BUCKET),
            enable_sha256: rest_request.form(PEER_REST_ENABLE_SHA256) == "true",
            enable_multipart: rest_request.form(PEER_REST_ENABLE_MULTIPART) == "true",
            creds: u.credentials.clone(),
            ..Default::default()
        };
        let (app, ctx) = (self.app, rest_request.ctx.clone());
        let work = async move {
            let result = self_speed_test(app, &ctx, options).await.unwrap_or_else(|e| SpeedTestResult { error: e.to_string(), ..Default::default() });
            gob_bytes(&result)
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
        let work = async move { gob_bytes(&drive_speed_test(app, &ctx, options).await) };
        Ok(keepalive_response(work.boxed(), rest_request.ctx.clone(), None).await)
    }

    async fn get_replication_mrf(self: Arc<Self>, rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        let bucket_name = rest_request.form(PEER_REST_BUCKET);
        let Some(pool) = self.app.repl.replication_pool.get_value().await else {
            return Err(PeerError::ServerNotInitialized.into());
        };
        let mut mrf = pool.get_mrf(&rest_request.ctx, &bucket_name).await?;
        let (sender, receiver) = tokio::sync::mpsc::channel::<bytes::Bytes>(8);
        // One encoder for the whole stream: it sends every type definition once.
        tokio::spawn(async move {
            let (buffer, ctx) = (SharedBuf::default(), Ctx::background());
            let mut enc = gob::new_encoder(buffer.clone());
            while let Some(m) = mrf.recv().await {
                if let Err(err) = enc.encode_value(&m) {
                    peers_log_if(&ctx, Some(&anyhow!("Encoding mrf failed: {}", err)), &[]);
                    return;
                }
                if sender.send(buffer.take().into()).await.is_err() {
                    return;
                }
            }
        });
        let stream = futures::stream::unfold(receiver, |mut receiver| async move { receiver.recv().await.map(|b| (Ok::<_, std::io::Error>(b), receiver)) });
        Ok(Response::new(axum::body::Body::from_stream(futures::StreamExt::fuse(stream))))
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
            // A disconnection before globalNetPerfMinDuration (with a margin of error of 1 sec) means the network is not
            // stable: logging it helps in debugging network issues.
            if !s3lite_errkit::is_stream_end(&error) && connect_time.elapsed() < (GLOBAL_NET_PERF_MIN_DURATION - Duration::from_secs(1)) {
                peers_log_if(&rest_request.ctx, Some(&error), &[]);
            }
            return Ok(empty_reply());
        }
    }

    async fn net_speed_test(self: Arc<Self>, rest_request: RestReq) -> Reply {
        self.valid(&rest_request)?;
        let duration = match s3lite_time::parse_signed_duration(&rest_request.form(PEER_REST_DURATION)) {
            Ok(v) if v.as_secs_f64() != 0.0 => v.to_std(),
            _ => Duration::from_secs(10),
        };
        let result = netperf(self.app, &rest_request.ctx, Duration::from_secs(duration.as_secs_f64().round() as u64)).await;
        Ok(gob_reply(&result)?)
    }
}

/// Method suffix, the query keys the call requires, trace name and handler of every HTTP call.
const ROUTES: [(&str, &[&str], &str, Handler); 10] = [
    (PEER_REST_METHOD_HEALTH, &[], "peer.Health", |s, r| s.health(r).boxed()),
    (PEER_REST_METHOD_VERIFY_BINARY, &[PEER_RESTURL, PEER_REST_SHA256_SUM, PEER_REST_RELEASE_INFO], "peer.VerifyBinary", |s, r| s.verify_binary(r).boxed()),
    (PEER_REST_METHOD_COMMIT_BINARY, &[], "peer.CommitBinary", |s, r| s.commit_binary(r).boxed()),
    (PEER_REST_METHOD_GET_REPLICATION_MRF, &[PEER_REST_BUCKET], "peer.GetReplicationMRF", |s, r| s.get_replication_mrf(r).boxed()),
    (PEER_REST_METHOD_START_PROFILING, &[PEER_REST_PROFILER], "peer.StartProfiling", |s, r| s.start_profiling(r).boxed()),
    (PEER_REST_METHOD_DOWNLOAD_PROFILING_DATA, &[], "peer.DownloadProfilingData", |s, r| s.download_profiling_data(r).boxed()),
    (PEER_REST_METHOD_SPEED_TEST, &[], "peer.SpeedTest", |s, r| s.speed_test(r).boxed()),
    (PEER_REST_METHOD_DRIVE_SPEED_TEST, &[], "peer.DriveSpeedTest", |s, r| s.drive_speed_test(r).boxed()),
    (PEER_REST_METHOD_NETPERF, &[], "peer.Netperf", |s, r| s.net_speed_test(r).boxed()),
    (PEER_REST_METHOD_DEV_NULL, &[], "peer.DevNull", |s, r| s.dev_null(r).boxed()),
];

async fn peer_dispatch(State(server): State<Arc<PeerRESTServer>>, req: axum::extract::Request) -> Response {
    let call = req.uri().path().strip_prefix(&format!("{PEER_REST_PREFIX}{PEER_REST_VERSION_PREFIX}")).map(str::to_string);
    let route = call.and_then(|call| ROUTES.iter().find(|(suffix, ..)| *suffix == call));
    let Some((_, keys, name, handler)) = route.filter(|_| req.method() == http::Method::POST) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let r = RestReq::new(req);
    if !keys.iter().all(|k| r.has_form(k)) {
        return StatusCode::NOT_FOUND.into_response();
    }
    named(name, handler(server, r).await.unwrap_or_else(IntoResponse::into_response))
}

/// The router of the HTTP calls of the peer REST server.
pub(crate) fn peer_http_router(server: Arc<PeerRESTServer>) -> axum::Router {
    let path = format!("{PEER_REST_PREFIX}/{{*rest}}");
    axum::Router::new().route(&path, axum::routing::any(peer_dispatch)).with_state(server)
}
