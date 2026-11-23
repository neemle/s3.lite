//! Sites of a site replication setup in one test process. Every [`SiteNode`] is a [`TestServer`] (own drives, object layer and
//! `AppState`) with a loopback listener that serves what a peer calls in production: the site RPC (gRPC, the backend of
//! `s3lite-services`, optionally behind a fault decorator) and the few S3 calls site replication makes of a peer (ListBuckets,
//! HeadBucket, GetBucketVersioning, the liveness probe), answered from the object layer of the site.
use s3lite_services::cmd::{InfraState, BucketsState};
use crate::services_server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper_util::rt::{TokioExecutor, TokioIo};
use s3lite_admin_types::PeerSite;
use s3lite_ctx::Ctx;
use async_trait::async_trait;
use s3lite_config::internal::config;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_types::cmd::endpoint;
use s3lite_types::cmd::bucket_options::BucketOptions;
use s3lite_types::prelude::Result;
use base64::Engine as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_services::cmd::AppState;
use s3lite_services::cmd::site_rpc_backend::SiteRpc;
use s3lite_sitepb::{Perm, SiteBackend, pb};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::task::{JoinHandle, JoinSet};
use tonic::Status;
use tower::Service;

/// What the fault decorator of a site does to the calls of its peers: calls are recorded, delayed and failed by name
/// (`join`, `edit_peer`, `remove_peer`, `edit_state`, `meta_info`, `replicate_iam_item`, `iam_revisions`, `bucket_op`,
/// `replicate_bucket_meta`, `idp_settings`, `net_perf`, `dev_null`, `info`).
#[derive(Default)]
pub struct Faults {
    failures: Mutex<HashMap<String, Status>>,
    delay: Mutex<Duration>,
    calls: Mutex<Vec<String>>,
    s3_failing: std::sync::atomic::AtomicBool,
}

impl Faults {
    /// The next calls of `call` fail with `status`.
    pub fn fail(&self, call: &str, status: Status) {
        self.failures.lock().unwrap().insert(call.to_string(), status);
    }

    /// Every call waits `delay` before it is answered.
    pub fn delay_all(&self, delay: Duration) {
        *self.delay.lock().unwrap() = delay;
    }

    /// The S3 front of the site answers every call with a server error (the RPC keeps working).
    pub fn fail_s3(&self, failing: bool) {
        self.s3_failing.store(failing, std::sync::atomic::Ordering::SeqCst);
    }

    /// Removes all failures and the delay.
    pub fn heal(&self) {
        self.failures.lock().unwrap().clear();
        *self.delay.lock().unwrap() = Duration::ZERO;
        self.s3_failing.store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// The calls that reached the site, in order.
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    /// How many times `call` reached the site.
    pub fn count(&self, call: &str) -> usize {
        self.calls.lock().unwrap().iter().filter(|name| name.as_str() == call).count()
    }

    async fn gate(&self, call: &str) -> Result<(), Status> {
        self.calls.lock().unwrap().push(call.to_string());
        let delay = *self.delay.lock().unwrap();
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        match self.failures.lock().unwrap().get(call) {
            Some(status) => Err(status.clone()),
            None => Ok(()),
        }
    }
}

/// The site backend of a site behind the faults.
struct FaultyBackend {
    inner: SiteRpc,
    faults: Arc<Faults>,
}

#[async_trait::async_trait]
impl SiteBackend for FaultyBackend {
    async fn secret_of(&self, access_key: &str, perm: Perm) -> Option<String> {
        self.inner.secret_of(access_key, perm).await
    }
    async fn info(&self, request: pb::Empty) -> Result<pb::InfoReply, Status> {
        self.faults.gate("info").await?;
        self.inner.info(request).await
    }
    async fn join(&self, request: pb::JoinRequest) -> Result<(), Status> {
        self.faults.gate("join").await?;
        self.inner.join(request).await
    }
    async fn edit_peer(&self, request: pb::PeerInfo) -> Result<(), Status> {
        self.faults.gate("edit_peer").await?;
        self.inner.edit_peer(request).await
    }
    async fn remove_peer(&self, request: pb::RemoveRequest) -> Result<(), Status> {
        self.faults.gate("remove_peer").await?;
        self.inner.remove_peer(request).await
    }
    async fn edit_state(&self, request: pb::StateRequest) -> Result<(), Status> {
        self.faults.gate("edit_state").await?;
        self.inner.edit_state(request).await
    }
    async fn meta_info(&self, request: pb::MetaInfoRequest) -> Result<pb::Document, Status> {
        self.faults.gate("meta_info").await?;
        self.inner.meta_info(request).await
    }
    async fn replicate_iam_item(&self, doc: pb::Document) -> Result<(), Status> {
        self.faults.gate("replicate_iam_item").await?;
        self.inner.replicate_iam_item(doc).await
    }
    async fn iam_revisions(&self, request: pb::IamRevisionsRequest) -> Result<pb::IamRevisionsReply, Status> {
        self.faults.gate("iam_revisions").await?;
        self.inner.iam_revisions(request).await
    }
    async fn bucket_op(&self, request: pb::BucketOpRequest) -> Result<(), Status> {
        self.faults.gate("bucket_op").await?;
        self.inner.bucket_op(request).await
    }
    async fn replicate_bucket_meta(&self, doc: pb::Document) -> Result<(), Status> {
        self.faults.gate("replicate_bucket_meta").await?;
        self.inner.replicate_bucket_meta(doc).await
    }
    async fn idp_settings(&self, request: pb::Empty) -> Result<pb::Document, Status> {
        self.faults.gate("idp_settings").await?;
        self.inner.idp_settings(request).await
    }
    async fn net_perf(&self, request: pb::NetPerfRequest) -> Result<pb::NetPerfReply, Status> {
        self.faults.gate("net_perf").await?;
        self.inner.net_perf(request).await
    }
    async fn dev_null(&self, body: tonic::Streaming<pb::Chunk>) -> Result<(), Status> {
        self.faults.gate("dev_null").await?;
        self.inner.dev_null(body).await
    }
}

type Body = tonic::body::Body;

fn answer(status: u16, body: String) -> http::Response<Body> {
    http::Response::builder().status(status).header("content-type", "application/xml").body(Body::new(Full::new(Bytes::from(body)))).unwrap()
}

/// The S3 calls of site replication on a peer, answered from the object layer of the site.
async fn s3_front(app: &'static AppState, scratch: Scratch, faults: Arc<Faults>, request: http::Request<hyper::body::Incoming>) -> http::Response<Body> {
    if faults.s3_failing.load(std::sync::atomic::Ordering::SeqCst) {
        return answer(503, "<Error><Code>ServiceUnavailable</Code><Message>failing on purpose</Message></Error>".to_string());
    }
    let path = request.uri().path().trim_matches('/').to_string();
    let query = request.uri().query().unwrap_or_default().to_string();
    let method = request.method().as_str().to_string();
    if path.contains('/') && !path.starts_with("minio/") && query.is_empty() {
        return scratch_object(&scratch, &method, &path, request).await;
    }
    match (method.as_str(), path.as_str(), query.as_str()) {
        ("GET", "", _) => list_buckets_answer(&app.infra).await,
        ("GET" | "HEAD", "minio/health/live" | "minio/health/ready", _) => answer(200, String::new()),
        ("HEAD", bucket, "") => bucket_head_answer(&app.infra, bucket).await,
        ("GET", bucket, "versioning=" | "versioning") => versioning_answer(&app.buckets, bucket).await,
        ("GET", bucket, "object-lock=" | "object-lock") => object_lock_answer(&app.buckets, bucket).await,
        _ => answer(501, "<Error><Code>NotImplemented</Code><Message>not served by the site fake</Message></Error>".to_string()),
    }
}

/// The bucket listing (`GET /`) of the site.
async fn list_buckets_answer(infra: &'static InfraState) -> http::Response<Body> {
    let ctx = Ctx::background();
    let server_objects = infra.object_layer().expect("object layer");
    let buckets = server_objects.list_buckets(&ctx, BucketOptions::default()).await.unwrap_or_default();
    let listed: String = buckets.iter().map(|bucket| format!("<Bucket><Name>{}</Name><CreationDate>{}</CreationDate></Bucket>", bucket.name, bucket.created.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))).collect();
    answer(200, format!("<ListAllMyBucketsResult><Owner><ID>site</ID></Owner><Buckets>{listed}</Buckets></ListAllMyBucketsResult>"))
}

/// `HEAD /bucket`: 200 when the site has the bucket, else 404.
async fn bucket_head_answer(infra: &'static InfraState, bucket: &str) -> http::Response<Body> {
    let ctx = Ctx::background();
    let server_objects = infra.object_layer().expect("object layer");
    let found = server_objects.get_bucket_info(&ctx, bucket, BucketOptions::default()).await.is_ok();
    answer(if found { 200 } else { 404 }, String::new())
}

/// `GET /bucket?versioning`.
async fn versioning_answer(buckets: &'static BucketsState, bucket: &str) -> http::Response<Body> {
    let status = if buckets.bucket_versioning_sys.enabled(bucket).await { "<Status>Enabled</Status>" } else { "" };
    answer(200, format!("<VersioningConfiguration>{status}</VersioningConfiguration>"))
}

/// `GET /bucket?object-lock`.
async fn object_lock_answer(buckets: &'static BucketsState, bucket: &str) -> http::Response<Body> {
    match buckets.bucket_object_lock_sys.get_value(bucket).await {
        Ok(config) if config.lock_enabled => answer(200, "<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>".to_string()),
        _ => answer(404, "<Error><Code>ObjectLockConfigurationNotFoundError</Code><Message>no lock</Message></Error>".to_string()),
    }
}

/// The objects the speed tests of a site write and read: they live in memory, the content is of no interest.
type Scratch = Arc<Mutex<HashMap<String, Bytes>>>;

async fn scratch_object(scratch: &Scratch, method: &str, path: &str, request: http::Request<hyper::body::Incoming>) -> http::Response<Body> {
    match method {
        "PUT" => {
            let content = request.into_body().collect().await.map(http_body_util::Collected::to_bytes).unwrap_or_default();
            scratch.lock().unwrap().insert(path.to_string(), content);
            http::Response::builder().status(200).header("etag", "\"0123456789abcdef\"").body(Body::empty()).unwrap()
        }
        "GET" => match scratch.lock().unwrap().get(path).cloned() {
            Some(content) => http::Response::builder()
                .status(200)
                .header("etag", "\"0123456789abcdef\"")
                .header("last-modified", "Wed, 21 Oct 2015 07:28:00 GMT")
                .header("content-type", "application/octet-stream")
                .body(Body::new(Full::new(content)))
                .unwrap(),
            None => answer(404, "<Error><Code>NoSuchKey</Code><Message>no such key</Message></Error>".to_string()),
        },
        _ => answer(501, "<Error><Code>NotImplemented</Code><Message>not served by the site fake</Message></Error>".to_string()),
    }
}

/// A call of a peer: the RPC to the routes of the site, anything else to the S3 front.
async fn answer_call(mut routes: tonic::service::Routes, app: &'static AppState, front: (Scratch, Arc<Faults>), request: http::Request<hyper::body::Incoming>) -> Result<http::Response<Body>, std::convert::Infallible> {
    let is_rpc = request.headers().get("content-type").and_then(|value| value.to_str().ok()).is_some_and(|value| value.starts_with("application/grpc"));
    if !is_rpc {
        return Ok(s3_front(app, front.0, front.1, request).await);
    }
    routes.call(request).await.map(|response| response.map(Body::new))
}

/// The accept loop of a site: every connection of a peer is served by the RPC routes and the S3 front.
async fn accept_peers(listener: TcpListener, routes: tonic::service::Routes, app: &'static AppState, front: (Scratch, Arc<Faults>)) {
    let mut connections = JoinSet::new();
    loop {
        let Ok((stream, _)) = listener.accept().await else { return };
        let (routes, front) = (routes.clone(), front.clone());
        let service = hyper::service::service_fn(move |request: http::Request<hyper::body::Incoming>| answer_call(routes.clone(), app, front.clone(), request));
        connections.spawn(async move {
            let builder = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new());
            let _ = builder.serve_connection(TokioIo::new(stream), service).await;
        });
    }
}

/// One site: a server of the services layer and the loopback listener its peers call.
pub struct SiteNode {
    pub server: TestServer,
    pub faults: Arc<Faults>,
    address: SocketAddr,
    scratch: Scratch,
    front: Mutex<Option<JoinHandle<()>>>,
}

impl SiteNode {
    /// A running site with a listener; the root user of the site is the user of its peers.
    pub async fn start(tag: &str) -> SiteNode {
        let server = TestServer::start(tag).await;
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
        let address = listener.local_addr().expect("address");
        let node = SiteNode { server, faults: Arc::new(Faults::default()), address, scratch: Scratch::default(), front: Mutex::new(None) };
        node.serve(listener);
        node
    }

    fn serve(&self, listener: TcpListener) {
        let app = self.server.app;
        let routes = s3lite_sitepb::routes(FaultyBackend { inner: SiteRpc { host: app.host_ports(), app }, faults: self.faults.clone() });
        let (scratch, faults) = (self.scratch.clone(), self.faults.clone());
        let front = tokio::spawn(accept_peers(listener, routes, app, (scratch, faults)));
        *self.front.lock().unwrap() = Some(front);
    }

    /// `http://127.0.0.1:port`: where the peers of this site call it.
    pub fn endpoint(&self) -> String {
        format!("http://{}", self.address)
    }

    /// The description of this site in an add request: its name, endpoint and root credentials.
    pub fn peer_site(&self, name: &str) -> PeerSite {
        PeerSite { name: name.to_string(), endpoint: self.endpoint(), access_key: ROOT_ACCESS_KEY.to_string(), secret_key: ROOT_SECRET_KEY.to_string() }
    }

    /// The speed tests of this site call the S3 front of the site, as the server calls its own address in production.
    pub fn aim_local_s3_client_here(&self) {
        let app = self.server.app;
        let host_port = self.address.to_string();
        *app.cells.rt.local_node_name.write() = host_port.clone();
        let creds = s3lite_s3client::pkg::credentials::new_static_v4(ROOT_ACCESS_KEY, ROOT_SECRET_KEY, "");
        let client = s3lite_s3client::new(&host_port, s3lite_s3client::Options::<()> { creds, ..Default::default() }).expect("s3 client");
        *app.cells.rt.srv_client.write() = Some(Arc::new(client));
    }

    /// The listener goes away with all its connections: the site is down for its peers.
    pub fn go_down(&self) {
        if let Some(front) = self.front.lock().unwrap().take() {
            front.abort();
        }
    }

    /// The site listens again on the address it had.
    pub async fn come_up(&self) {
        let listener = TcpListener::bind(self.address).await.expect("rebind");
        self.serve(listener);
    }
}

impl Drop for SiteNode {
    fn drop(&mut self) {
        self.go_down();
    }
}

/// Two sites that do not know each other yet.
pub async fn two_sites(tag: &str) -> (SiteNode, SiteNode) {
    (SiteNode::start(&format!("{tag}-a")).await, SiteNode::start(&format!("{tag}-b")).await)
}
