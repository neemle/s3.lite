//! The HTTP half of the peer REST server (the grid half is registered in `registerPeerRESTHandlers`): the calls that
//! stream or run long (binary update, profiling, speed tests, replication MRF) as axum handlers under
//! `/minio/peer/<version>/<method>`.
use super::super::rest_kit::{self, PeerErr, RestReq, bytes_reply, empty_reply, gob_reply, keepalive_response, named};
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
type Handler = fn(Arc<peerRESTServer>, RestReq) -> BoxFuture<'static, Reply>;

/// A blocking `Read` over a request body, for the code that stages a binary from a reader.
struct SyncBody(rest_kit::req::BodyReader);

impl std::io::Read for SyncBody {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        s3lite_rt::block_on(self.0.read(buf))
    }
}

/// `std::io::Write` into a buffer that a task drains between two writes.
#[derive(Clone, Default)]
struct SharedBuf(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for SharedBuf {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extend_from_slice(b);
        Ok(b.len())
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
    let mut buf = Vec::new();
    gob::NewEncoder(&mut buf).Encode(v)?;
    Ok(buf)
}

impl peerRESTServer {
    /// Authenticates the request: a valid token of the root credentials and a time within the skew.
    fn valid(&self, r: &RestReq) -> std::result::Result<(), PeerErr> {
        storageRequestValidate(&self.app.iam, r.header("authorization"), r.header("x-minio-time"))?;
        Ok(())
    }

    async fn health(self: Arc<Self>, r: RestReq) -> Reply {
        self.valid(&r)?;
        Ok(empty_reply())
    }

    async fn verify_binary(self: Arc<Self>, mut r: RestReq) -> Reply {
        self.valid(&r)?;
        if self.app.rt.inplace_update_disabled.load(Ordering::SeqCst) {
            return Err(UpdateError::InplaceDisabled.into());
        }
        if r.content_length() < 0 {
            return Err(RequestError::InvalidArgument.into());
        }
        let u = url::Parse(&r.form(peerRESTURL))?;
        let sha256Sum = hex::decode(r.form(peerRESTSha256Sum))?;
        let releaseInfo = r.form(peerRESTReleaseInfo);
        let lrTime = releaseInfoToReleaseTime(&releaseInfo)?;
        if lrTime.saturating_duration_since(*self.app.life.current_release_time.read()) <= Duration::ZERO {
            return Err(anyhow!("server is running the latest version: {}", Version).into());
        }
        let zr = zstd::stream::read::Decoder::new(SyncBody(r.body_reader()))?;
        verifyBinary(self.app, &u, (&sha256Sum, &releaseInfo), getSrvMode(&self.app.rt), zr).await?;
        Ok(empty_reply())
    }

    async fn commit_binary(self: Arc<Self>, r: RestReq) -> Reply {
        self.valid(&r)?;
        if self.app.rt.inplace_update_disabled.load(Ordering::SeqCst) {
            return Err(UpdateError::InplaceDisabled.into());
        }
        commitBinary(self.app)?;
        Ok(empty_reply())
    }

    async fn start_profiling(self: Arc<Self>, r: RestReq) -> Reply {
        self.valid(&r)?;
        let profilerNames = r.form(peerRESTProfiler);
        let profiles: Vec<&str> = profilerNames.split(',').collect();
        let _guard = self.app.tele.profiler_mu.lock();
        let mut running = self.app.tele.profiler.lock();
        // Stop profiler of all types if already running
        for p in &profiles {
            if let Some(v) = running.remove(*p) {
                let _ = v.Stop();
            }
        }
        for profiler in profiles {
            running.insert(profiler.to_string(), startProfiler(profiler)?);
        }
        Ok(empty_reply())
    }

    async fn download_profiling_data(self: Arc<Self>, r: RestReq) -> Reply {
        self.valid(&r)?;
        Ok(gob_reply(&getProfileData(&self.app.tele)?)?)
    }

    async fn speed_test(self: Arc<Self>, r: RestReq) -> Reply {
        self.valid(&r)?;
        if self.app.infra.object_layer().is_none() {
            return Err(PeerError::ServerNotInitialized.into());
        }
        let (u, uok) = self.app.iam.iam_sys.GetUser(&r.ctx, &r.form(peerRESTAccessKey)).await;
        if !uok {
            return Err(AuthTokenError::Authentication.into());
        }
        let opts = speedTestOpts {
            objectSize: r.form(peerRESTSize).parse::<isize>().unwrap_or((64 * units::MIB) as isize),
            concurrency: r.form(peerRESTConcurrent).parse::<isize>().unwrap_or(32),
            duration: s3lite_time::parse_signed_duration(&r.form(peerRESTDuration)).map_or(Duration::from_secs(10), |d| d.to_std()),
            storageClass: r.form(peerRESTStorageClass),
            bucketName: r.form(peerRESTBucket),
            enableSha256: r.form(peerRESTEnableSha256) == "true",
            enableMultipart: r.form(peerRESTEnableMultipart) == "true",
            creds: u.Credentials.clone(),
            ..Default::default()
        };
        let (app, ctx) = (self.app, r.ctx.clone());
        let work = async move {
            let result = selfSpeedTest(app, &ctx, opts).await.unwrap_or_else(|e| SpeedTestResult { Error: e.to_string(), ..Default::default() });
            gob_bytes(&result)
        };
        Ok(keepalive_response(work.boxed(), r.ctx.clone(), None).await)
    }

    async fn drive_speed_test(self: Arc<Self>, r: RestReq) -> Reply {
        self.valid(&r)?;
        if self.app.infra.object_layer().is_none() {
            return Err(PeerError::ServerNotInitialized.into());
        }
        let opts = admin_types::DriveSpeedTestOpts {
            Serial: r.form("serial") == "true",
            BlockSize: r.form("blocksize").parse::<u64>().unwrap_or((4 * units::MIB) as u64),
            FileSize: r.form("filesize").parse::<u64>().unwrap_or((1 * units::GIB) as u64),
            ..Default::default()
        };
        let (app, ctx) = (self.app, r.ctx.clone());
        let work = async move { gob_bytes(&driveSpeedTest(app, &ctx, opts).await) };
        Ok(keepalive_response(work.boxed(), r.ctx.clone(), None).await)
    }

    async fn get_replication_mrf(self: Arc<Self>, r: RestReq) -> Reply {
        self.valid(&r)?;
        let bucketName = r.form(peerRESTBucket);
        let Some(pool) = self.app.repl.replication_pool.Get().await else {
            return Err(PeerError::ServerNotInitialized.into());
        };
        let mut mrf = pool.getMRF(&r.ctx, &bucketName).await?;
        let (tx, rx) = tokio::sync::mpsc::channel::<bytes::Bytes>(8);
        // One encoder for the whole stream: it sends every type definition once.
        tokio::spawn(async move {
            let (buf, ctx) = (SharedBuf::default(), Ctx::background());
            let mut enc = gob::NewEncoder(buf.clone());
            while let Some(m) = mrf.recv().await {
                if let Err(err) = enc.Encode(&m) {
                    peersLogIf(&ctx, Some(&anyhow!("Encoding mrf failed: {}", err)), &[]);
                    return;
                }
                if tx.send(buf.take().into()).await.is_err() {
                    return;
                }
            }
        });
        let stream = futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|b| (Ok::<_, std::io::Error>(b), rx)) });
        Ok(Response::new(axum::body::Body::from_stream(futures::StreamExt::fuse(stream))))
    }

    async fn dev_null(self: Arc<Self>, mut r: RestReq) -> Reply {
        self.valid(&r)?;
        self.app.infra.net_perf_rx.Connect();
        let _defer = scopeguard::guard((), |_| self.app.infra.net_perf_rx.Disconnect());
        let connectTime = Timestamp::now();
        let (mut sink, mut body) = (tokio::io::sink(), r.body_reader());
        loop {
            let (n, err) = copy_n_end(&mut sink, &mut body, 128 * units::KIB as i64).await;
            self.app.infra.net_perf_rx.RX.fetch_add(n as u64, Ordering::SeqCst);
            let Some(err) = err else { continue };
            // A disconnection before globalNetPerfMinDuration (with a margin of error of 1 sec) means the network is not
            // stable: logging it helps in debugging network issues.
            if !s3lite_errkit::is_stream_end(&err) && connectTime.elapsed() < (globalNetPerfMinDuration - Duration::from_secs(1)) {
                peersLogIf(&r.ctx, Some(&err), &[]);
            }
            return Ok(empty_reply());
        }
    }

    async fn net_speed_test(self: Arc<Self>, r: RestReq) -> Reply {
        self.valid(&r)?;
        let duration = match s3lite_time::parse_signed_duration(&r.form(peerRESTDuration)) {
            Ok(v) if v.as_secs_f64() != 0.0 => v.to_std(),
            _ => Duration::from_secs(10),
        };
        let result = netperf(self.app, &r.ctx, Duration::from_secs(duration.as_secs_f64().round() as u64)).await;
        Ok(gob_reply(&result)?)
    }
}

/// Method suffix, the query keys the call requires, trace name and handler of every HTTP call.
const ROUTES: [(&str, &[&str], &str, Handler); 10] = [
    (peerRESTMethodHealth, &[], "peer.Health", |s, r| s.health(r).boxed()),
    (peerRESTMethodVerifyBinary, &[peerRESTURL, peerRESTSha256Sum, peerRESTReleaseInfo], "peer.VerifyBinary", |s, r| s.verify_binary(r).boxed()),
    (peerRESTMethodCommitBinary, &[], "peer.CommitBinary", |s, r| s.commit_binary(r).boxed()),
    (peerRESTMethodGetReplicationMRF, &[peerRESTBucket], "peer.GetReplicationMRF", |s, r| s.get_replication_mrf(r).boxed()),
    (peerRESTMethodStartProfiling, &[peerRESTProfiler], "peer.StartProfiling", |s, r| s.start_profiling(r).boxed()),
    (peerRESTMethodDownloadProfilingData, &[], "peer.DownloadProfilingData", |s, r| s.download_profiling_data(r).boxed()),
    (peerRESTMethodSpeedTest, &[], "peer.SpeedTest", |s, r| s.speed_test(r).boxed()),
    (peerRESTMethodDriveSpeedTest, &[], "peer.DriveSpeedTest", |s, r| s.drive_speed_test(r).boxed()),
    (peerRESTMethodNetperf, &[], "peer.Netperf", |s, r| s.net_speed_test(r).boxed()),
    (peerRESTMethodDevNull, &[], "peer.DevNull", |s, r| s.dev_null(r).boxed()),
];

async fn peer_dispatch(State(server): State<Arc<peerRESTServer>>, req: axum::extract::Request) -> Response {
    let call = req.uri().path().strip_prefix(&format!("{peerRESTPrefix}{peerRESTVersionPrefix}")).map(str::to_string);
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
pub fn peerHttpRouter(server: Arc<peerRESTServer>) -> axum::Router {
    let path = format!("{peerRESTPrefix}/{{*rest}}");
    axum::Router::new().route(&path, axum::routing::any(peer_dispatch)).with_state(server)
}
