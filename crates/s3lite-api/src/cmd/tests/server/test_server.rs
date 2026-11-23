use crate::cmd::*;
use crate::internal::http as xhttp;
use crate::s3_client as s3c;
use axum::body::Body;
use crate::internal::{auth, hash};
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
use crate::cmd::tests::server::constants::{DRIVES, ROOT_ACCESS_KEY, ROOT_SECRET_KEY};
use crate::cmd::tests::server::reply::Reply;
use crate::cmd::tests::server::call::Call;
use crate::cmd::tests::server::setup::Setup;
use crate::cmd::tests::server::server_functions::{free_port, initialize, listen_on, signed_request, wire};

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
