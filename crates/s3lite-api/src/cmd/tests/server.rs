//! A server in the test process: one pool of four temporary drives under a real object layer, the service shells the boot
//! wires (IAM, bucket metadata, config, notification, replication, tiers), the root credentials, and a client that signs
//! its calls (SigV4) and sends them through the admin router. The integration tests of the handlers share it, so a handler is
//! driven the way a caller drives it: signed request in, reply out.
use axum::body::Body;
use axum::routing::get;
use crate::cmd::{bucket, content_type, serve};
use crate::cmd::api_v1::admin_routes;
use crate::cmd::routers::configure_surfaces;
use crate::cmd::sts_handlers::sts_routes;
use s3lite_config::internal::config;
use s3lite_config::internal::config::drive;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::cmd::object_api_interface::{MakeBucketOptions, ObjectOptions};
use s3lite_ports::hubs::iam::IamLifecycle;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef};
use s3lite_services::cmd::{
    AppState, AuthCtx, AuthPorts, BatchSlots, BucketMetadataRegistry, BucketQuotaQueries,
    IamStoreSlots, IlmSlots, ObjectIO, ObjectLayerDeps, ObjectLayerDepsFromState,
    PoolDecommissionControl, ServerOptions, SiteReplicationStartup, SrDepsPorts,
    TierConfigReloading, TierLookup, authenticate_node, bucket_metadata_sys, iam_sys,
    init_background_replication, init_help, init_metrics_resource, init_metrics_v2,
    install_request_auth, install_site_replication, metacache_of, new_batch_job_pool,
    new_bucket_metadata_sys, new_bucket_object_lock_sys_over, new_bucket_quota_sys_over,
    new_bucket_sse_config_sys, new_bucket_target_sys, new_bucket_versioning_sys_over,
    new_config_sys_with, new_console_logger, new_erasure_server_pools, new_event_notifier,
    new_iam_handle, new_lifecycle_sys_over, new_notification_handle, new_policy_sys_over,
    new_site_resync_metrics, new_tier_config_mgr, new_transition_state, payload_hash, pools,
    s3_client, service, tiers,
};
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::cmd::endpoint::{EndpointServerPools, url};
use s3lite_types::reloc::readers::new_put_obj_reader;
use s3lite_xl_storage::cmd::open;
use s3lite_xl_storage::host::XlStorageHost;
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
use crate::internal::auth;
use crate::internal::hash;
use crate::internal::http as xhttp;
use crate::s3_client as s3c;
use crate::s3_client::pkg::credentials;
use s3lite_ctx::Ctx;
use s3lite_s3client::signer::{SignParams, SignRequest, sign_v4_with};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{EndpointCtx, create_server_endpoints};
use s3lite_types::reloc::layout::PoolDisksLayout;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tower::ServiceExt;

pub const ROOT_ACCESS_KEY: &str = "rootaccesskey";
pub const ROOT_SECRET_KEY: &str = "rootsecretkey1234";
pub(crate) const REGION: &str = "us-east-1";
const DRIVES: usize = 4;

/// What a call got back: status and the whole body.
pub(crate) struct Reply {
    pub status: u16,
    pub body: bytes::Bytes,
}

impl Reply {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|error| panic!("not JSON ({error}): {}", self.text()))
    }
}

/// One signed call.
pub(crate) struct Call<'a> {
    method: &'a str,
    path_and_query: &'a str,
    body: Vec<u8>,
    credentials: (&'a str, &'a str, &'a str),
    service: &'a str,
    content_type: Option<&'a str>,
}

/// How a test server starts.
pub(crate) struct Setup {
    /// The pools of four drives each.
    pub pools: usize,
    /// Lines of the server config (`sub-system key=value ...`), set before the identity providers initialize.
    pub config_lines: Vec<String>,
    /// Serve the surfaces and the S3 front on a real loopback port (the server then is its own S3 endpoint, as it is booted).
    pub listen: bool,
}

impl Default for Setup {
    fn default() -> Setup {
        Setup { pools: 1, config_lines: Vec::new(), listen: false }
    }
}

pub struct TestServer {
    pub app: &'static AppState,
    sts_router: axum::Router,
    directories: Vec<PathBuf>,
    http: Option<Arc<xhttp::Server>>,
    address: String,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        if let Some(http) = &self.http {
            let _ = http.shutdown();
        }
        for directory in &self.directories {
            let _ = std::fs::remove_dir_all(directory);
        }
    }
}

impl TestServer {
    /// A running single-node erasure server (four drives, parity two) with the root user.
    pub async fn start(tag: &str) -> TestServer {
        TestServer::start_pools(tag, 1).await
    }

    /// The same server with the given number of pools of four drives each.
    pub async fn start_pools(tag: &str, pool_count: usize) -> TestServer {
        TestServer::start_with(tag, pool_count, &[], false).await
    }

    /// A single-pool server whose configuration has the given lines (`sub-system key=value ...`, as the boot reads them from
    /// the config of the server) before the identity providers initialize.
    pub(crate) async fn start_configured(tag: &str, config_lines: &[String]) -> TestServer {
        TestServer::start_with(tag, 1, config_lines, false).await
    }

    /// A server that serves its surfaces and the S3 front on a loopback port, reached with [`TestServer::address`].
    pub(crate) async fn start_listening(tag: &str) -> TestServer {
        TestServer::start_setup(tag, Setup { listen: true, ..Setup::default() }).await
    }

    /// A server as the setup describes it.
    pub(crate) async fn start_setup(tag: &str, setup: Setup) -> TestServer {
        TestServer::start_with(tag, setup.pools, &setup.config_lines, setup.listen).await
    }

    async fn start_with(tag: &str, pool_count: usize, config_lines: &[String], listen: bool) -> TestServer {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
        let directories: Vec<PathBuf> = (0..pool_count * DRIVES).map(|drive| std::env::temp_dir().join(format!("s3lite-api-{tag}-{}-{nanos}-{drive}", std::process::id()))).collect();
        for directory in &directories {
            std::fs::create_dir_all(directory).unwrap();
        }
        let app: &'static AppState = Box::leak(Box::new(AppState::new()));
        app.cells.rt.is_cicd.store(true, Ordering::SeqCst);
        app.cells.rt.is_erasure.store(true, Ordering::SeqCst);
        let paths: Vec<String> = directories.iter().map(|directory| directory.to_str().unwrap().to_string()).collect();
        let layouts: Vec<PoolDisksLayout> = paths.chunks(DRIVES).map(|pool| PoolDisksLayout { cmdline: pool.join(" "), layout: vec![pool.to_vec()] }).collect();
        let address = if listen { format!("127.0.0.1:{}", free_port()) } else { "127.0.0.1:9000".to_string() };
        let (pools, _) = create_server_endpoints(&address, &layouts, false, &EndpointCtx::default()).expect("endpoints");
        *app.cells.rt.endpoints.write() = pools.clone();
        let credentials = auth::Credentials { access_key: ROOT_ACCESS_KEY.into(), secret_key: ROOT_SECRET_KEY.into(), ..Default::default() };
        *app.iam.active_cred.write() = credentials;
        wire(app);
        let ctx = Ctx::background();
        let parts = new_erasure_server_pools(&ctx, pools.clone(), ObjectLayerDeps::from_state(app)).await.expect("object layer");
        let objects = parts.install(app);
        tokio::time::timeout(Duration::from_secs(120), initialize(app, &ctx, objects, config_lines)).await.expect("the services of the server did not come up in two minutes");
        let http = if listen { Some(listen_on(app, &address, pools).await) } else { None };
        TestServer { app, sts_router: sts_routes(app).0, directories, http, address }
    }

    /// The `host:port` of the listener of [`TestServer::start_listening`].
    pub fn address(&self) -> &str {
        assert!(self.http.is_some(), "the server does not listen");
        &self.address
    }

    /// The internal S3 client of the server (the root user, over the address of the listener), as the boot makes it.
    pub(crate) fn s3_client(&self) -> Arc<s3c::Client> {
        self.app.cells.rt.srv_client.read().clone().expect("the server listens")
    }

    /// The object layer under the handlers.
    pub fn objects(&self) -> Arc<dyn ObjectLayer> {
        self.app.infra.object_layer().expect("object layer")
    }

    /// The bucket exists afterwards.
    pub async fn make_bucket(&self, bucket: &str) {
        self.objects().make_bucket(&Ctx::background(), bucket, MakeBucketOptions::default()).await.expect("bucket");
    }

    /// Stores an object through the object layer.
    pub async fn put_object(&self, bucket: &str, object: &str, data: &[u8]) -> ObjectInfo {
        let ctx = Ctx::background();
        let size = data.len() as i64;
        let source = Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(data.to_vec()))));
        let reader = hash::new_reader(&ctx, source, hash::Options { size, actual_size: size, ..Default::default() }).expect("reader");
        s3lite_ports::cmd::ObjectLayer::put_object(&*self.objects(), &ctx, ObjectRef::new(bucket, object), new_put_obj_reader(Arc::new(reader)), ObjectOptions::default()).await.expect("object")
    }

    /// The authorization header value of an internode call.
    pub(crate) fn internode_token(&self) -> String {
        authenticate_node(ROOT_ACCESS_KEY, ROOT_SECRET_KEY).expect("token")
    }

    /// A signed call as the root user.
    pub fn call<'a>(&self, method: &'a str, path_and_query: &'a str) -> Call<'a> {
        Call { method, path_and_query, body: Vec::new(), credentials: (ROOT_ACCESS_KEY, ROOT_SECRET_KEY, ""), service: "s3", content_type: None }
    }

    /// Sends the call through the admin router.
    pub async fn send(&self, call: Call<'_>) -> Reply {
        self.send_request(signed_request(call)).await
    }

    /// Sends the call signed as it is, with another body than its own (a stream that fails, say).
    pub(crate) async fn send_with_body(&self, call: Call<'_>, body: Body) -> Reply {
        let mut request = signed_request(call);
        *request.body_mut() = body;
        self.send_request(request).await
    }

    async fn send_request(&self, request: http::Request<Body>) -> Reply {
        let response = admin_routes(self.app).oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        let body = axum::body::to_bytes(body, 64 << 20).await.unwrap();
        Reply { status: parts.status.as_u16(), body }
    }

    /// Sends the call through the STS router (`POST /` of the S3 endpoint).
    pub(crate) async fn send_sts(&self, call: Call<'_>) -> Reply {
        let response = self.sts_router.clone().oneshot(signed_request(call)).await.unwrap();
        let (parts, body) = response.into_parts();
        let body = axum::body::to_bytes(body, 64 << 20).await.unwrap();
        Reply { status: parts.status.as_u16(), body }
    }

    /// Sends an unsigned form to the STS router, the way the web identity, LDAP and certificate logins call it.
    pub(crate) async fn send_unsigned_sts(&self, form: &str) -> Reply {
        let request = http::Request::builder().method("POST").uri("/").header("host", "127.0.0.1:9000").header("content-type", "application/x-www-form-urlencoded").body(Body::from(form.to_string())).unwrap();
        let response = self.sts_router.clone().oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        let body = axum::body::to_bytes(body, 64 << 20).await.unwrap();
        Reply { status: parts.status.as_u16(), body }
    }

    /// Sends an unsigned `POST /` whose parameters are in the query, as the logins by certificate and by custom token send them;
    /// with certificates (DER, leaf first) the request arrives on a TLS connection whose client sent them.
    pub async fn send_unsigned_sts_query(&self, query: &str, certificates: Option<Vec<Vec<u8>>>) -> Reply {
        let mut metadata = crate::internal::http::ConnMeta::detached();
        metadata.tls = certificates.map(|certificates| s3lite_tlskit::TlsConnInfo { peer_certificates: certificates.into_iter().map(rustls::pki_types::CertificateDer::from).collect(), ..Default::default() });
        let mut request = http::Request::builder().method("POST").uri(format!("/?{query}")).header("host", "127.0.0.1:9000").header("content-type", "application/x-www-form-urlencoded").body(Body::empty()).unwrap();
        request.extensions_mut().insert(metadata);
        let response = self.sts_router.clone().oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        let body = axum::body::to_bytes(body, 64 << 20).await.unwrap();
        Reply { status: parts.status.as_u16(), body }
    }

    /// Sends an unsigned form to the STS router as a client at the address `remote` (`host:port`) with the given extra headers.
    pub(crate) async fn send_unsigned_sts_from(&self, form: &str, remote: &str, headers: &[(&str, &str)]) -> Reply {
        let mut metadata = crate::internal::http::ConnMeta::detached();
        metadata.remote = remote.to_string();
        let mut builder = http::Request::builder().method("POST").uri("/").header("host", "127.0.0.1:9000").header("content-type", "application/x-www-form-urlencoded");
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        let mut request = builder.body(Body::from(form.to_string())).unwrap();
        request.extensions_mut().insert(metadata);
        let response = self.sts_router.clone().oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        let body = axum::body::to_bytes(body, 64 << 20).await.unwrap();
        Reply { status: parts.status.as_u16(), body }
    }

    /// Sends the call and hands back the reply before its body ends: the body of a stream is read frame by frame.
    pub async fn open(&self, call: Call<'_>) -> axum::response::Response {
        admin_routes(self.app).oneshot(signed_request(call)).await.unwrap()
    }

    pub async fn get(&self, path: &str) -> Reply {
        self.send(self.call("GET", path)).await
    }

    pub async fn put(&self, path: &str, body: impl Into<Vec<u8>>) -> Reply {
        self.send(self.call("PUT", path).body(body)).await
    }

    pub(crate) async fn post(&self, path: &str, body: impl Into<Vec<u8>>) -> Reply {
        self.send(self.call("POST", path).body(body)).await
    }

    pub async fn delete(&self, path: &str) -> Reply {
        self.send(self.call("DELETE", path)).await
    }
}

impl<'a> Call<'a> {
    pub fn body(mut self, body: impl Into<Vec<u8>>) -> Call<'a> {
        self.body = body.into();
        self
    }

    /// Signs for another service (`sts`) and names the content type of the body.
    pub(crate) fn for_service(mut self, service: &'a str, content_type: &'a str) -> Call<'a> {
        self.service = service;
        self.content_type = Some(content_type);
        self
    }

    pub(crate) fn as_user(mut self, access_key: &'a str, secret_key: &'a str) -> Call<'a> {
        self.credentials = (access_key, secret_key, "");
        self
    }

    pub(crate) fn with_session_token(mut self, access_key: &'a str, secret_key: &'a str, token: &'a str) -> Call<'a> {
        self.credentials = (access_key, secret_key, token);
        self
    }
}

/// The request of a call, signed with SigV4 for the service `s3`.
fn signed_request(call: Call<'_>) -> http::Request<Body> {
    let (path, query) = call.path_and_query.split_once('?').unwrap_or((call.path_and_query, ""));
    let query_pairs: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes()).map(|(key, value)| (key.into_owned(), value.into_owned())).collect();
    let payload_hash = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(&call.body));
    let mut request = SignRequest { method: call.method.to_string(), host: "127.0.0.1:9000".to_string(), path: path.to_string(), query: query_pairs, headers: Vec::new() };
    request.set_header("x-amz-content-sha256", &payload_hash);
    let (access_key, secret_key, token) = call.credentials;
    sign_v4_with(&mut request, &SignParams::new(access_key, secret_key, token, REGION), call.service, &payload_hash, Timestamp::now());
    let mut builder = http::Request::builder().method(call.method).uri(call.path_and_query).header("host", "127.0.0.1:9000");
    if let Some(content_type) = call.content_type {
        builder = builder.header("content-type", content_type);
    }
    for (name, value) in &request.headers {
        builder = builder.header(name, value);
    }
    builder.body(Body::from(call.body)).unwrap()
}

/// The service shells of the boot (`wire`): created empty, filled by [`initialize`].
fn wire(app: &'static AppState) {
    let ctx = Ctx::background();
    init_help(app.host_ports());
    metacache_of(app);
    *app.notify.notification_sys.write() = Some(new_notification_handle(app.cells.rt.endpoints.read().clone(), app));
    *app.notify.event_notifier.write() = Some(Arc::new(new_event_notifier(&ctx, app)));
    *app.buckets.bucket_metadata_sys.write() = Some(Arc::new(new_bucket_metadata_sys(app)));
    *app.repl.bucket_monitor.write() = Some(crate::internal::bucket::bandwidth::new_monitor(ctx.to_token(), 1));
    *app.iam.iam_sys.write() = Some(new_iam_handle(AuthCtx::of(app)));
    *app.buckets.policy_sys.write() = Some(Arc::new(new_policy_sys_over(&app.buckets.bucket_metadata_sys)));
    app.ilm.set_lifecycle_sys(Arc::from(new_lifecycle_sys_over(&app.buckets.bucket_metadata_sys, &app.tele, app.host_ports())));
    *app.buckets.bucket_sse_config_sys.write() = Some(Arc::new(*new_bucket_sse_config_sys(&app.buckets.bucket_metadata_sys)));
    install_request_auth(&app.iam);
    *app.buckets.bucket_object_lock_sys.write() = Some(Arc::new(new_bucket_object_lock_sys_over(&app.buckets.bucket_metadata_sys)));
    *app.buckets.bucket_quota_sys.write() = Some(Arc::new(new_bucket_quota_sys_over(&app.buckets.bucket_metadata_sys, app.buckets.bucket_storage_cache.clone(), &app.infra)));
    *app.buckets.bucket_versioning_sys.write() = Some(Arc::new(new_bucket_versioning_sys_over(&app.buckets.bucket_metadata_sys, app.host_ports())));
    init_metrics_resource(app);
    init_metrics_v2(app);
    *app.tele.console_sys.write() = Some(new_console_logger(&ctx, Box::new(std::io::sink())));
    install_site_replication(app);
    *app.repl.bucket_target_sys.write() = Some(new_bucket_target_sys(GLOBAL_CONTEXT.clone(), app));
    *app.tiers.tier_config_mgr.write() = Some(Arc::new(new_tier_config_mgr(&app.repl, app.host_ports())));
    app.ilm.set_transition_state(new_transition_state(GLOBAL_CONTEXT.clone(), app));
    *app.repl.site_resync_metrics.write() = Some(new_site_resync_metrics(&app.repl, &app.infra, &GLOBAL_CONTEXT));
}

/// A port that is free now and that no other server of this test process was given. The listeners of the server set
/// SO_REUSEPORT, so two servers that were handed the same released port would both bind it and the kernel would split the
/// connections between them (a peer then talks to the wrong server).
pub(super) fn free_port() -> u16 {
    static HANDED_OUT: std::sync::Mutex<Vec<u16>> = std::sync::Mutex::new(Vec::new());
    loop {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut handed_out = HANDED_OUT.lock().unwrap();
        if !handed_out.contains(&port) {
            handed_out.push(port);
            return port;
        }
    }
}

/// Serves the surfaces of the server and the S3 front on the address, and makes the internal client of the server for it.
async fn listen_on(app: &'static AppState, address: &str, pools: EndpointServerPools) -> Arc<xhttp::Server> {
    *app.cells.rt.local_node_name.write() = address.to_string();
    let options = s3c::Options {
        creds: credentials::new_static_v4(ROOT_ACCESS_KEY, ROOT_SECRET_KEY, ""),
        transport: app.repl.remote_target_transport.read().clone(),
        region: REGION.to_string(),
        max_retries: s3c::NO_RETRIES,
        ..Default::default()
    };
    *app.cells.rt.srv_client.write() = Some(Arc::new(s3c::new(address, &options).expect("client")));
    let (mut surfaces, management) = configure_surfaces(app, pools);
    surfaces.extend(management);
    let mut server = xhttp::new_server(vec![address.to_string()]);
    server
        .use_fallback(xhttp::not_found_fallback())
        .use_surfaces(surfaces)
        .use_front_service(s3lite_testkit::s3_front(app))
        .use_idle_timeout(Duration::from_secs(60))
        .use_read_timeout(Duration::from_secs(60))
        .use_write_timeout(Duration::from_secs(60))
        .use_read_header_timeout(Duration::from_secs(60))
        .use_base_context(&GLOBAL_CONTEXT.clone());
    let server = Arc::new(server);
    let serve = server.initialize(&GLOBAL_CONTEXT, |address, error| panic!("cannot listen on {address}: {error}")).await.expect("listener");
    tokio::spawn(serve());
    server
}

/// Adds the lines to the server config that the identity providers read when the IAM initializes.
fn apply_config_lines(app: &'static AppState, config_lines: &[String]) {
    if config_lines.is_empty() {
        return;
    }
    let mut server_config = app.cells.cfg.server_config.write();
    let mut config = server_config.clone().unwrap_or_default();
    config.read_config(&mut std::io::Cursor::new(config_lines.join("\n").into_bytes())).expect("config lines");
    *server_config = Some(config);
}

/// The stages of the boot after the object layer exists: configuration, IAM, bucket metadata, tiers, site replication.
async fn initialize(app: &'static AppState, ctx: &Ctx, objects: Arc<dyn ObjectLayer>, config_lines: &[String]) {
    let config_sys = new_config_sys_with(app);
    config_sys.initialize(&*objects).await.expect("config");
    apply_config_lines(app, config_lines);
    let iam_sys = app.iam.iam_sys.read().clone().unwrap();
    iam_sys.initialize(ctx, objects.clone(), None, Duration::from_secs(3600)).await;
    let bucket_metadata_sys = app.buckets.bucket_metadata_sys.read().clone().unwrap();
    let _ = bucket_metadata_sys.initialize(ctx, Vec::new(), Some(objects.clone())).await;
    let tiers = app.tiers.tier_config_mgr.read().clone().unwrap();
    let _ = tiers.initialize(ctx, objects.clone()).await;
    app.batch.set_batch_pool(Some(new_batch_job_pool(GLOBAL_CONTEXT.clone(), objects.clone(), 100, app)));
    init_background_replication(app, GLOBAL_CONTEXT.clone(), objects.clone());
    if let Some(system) = app.repl.site_replication_sys.clone() {
        let _ = system.initialize(ctx, objects).await;
    }
}
