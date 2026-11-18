//! A server in the test process: one pool of four temporary drives under a real object layer, the service shells the boot
//! wires (IAM, bucket metadata, config, notification, replication, tiers), the root credentials, and a client that signs
//! its calls (SigV4) and sends them through the admin router. The integration tests of the handlers share it, so a handler is
//! driven the way a caller drives it: signed request in, reply out.
use axum::body::Body;
use crate::cmd::*;
use crate::internal::auth;
use crate::internal::hash;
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
pub const REGION: &str = "us-east-1";
const DRIVES: usize = 4;

/// What a call got back: status and the whole body.
pub struct Reply {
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
pub struct Call<'a> {
    method: &'a str,
    path_and_query: &'a str,
    body: Vec<u8>,
    credentials: (&'a str, &'a str, &'a str),
    service: &'a str,
    content_type: Option<&'a str>,
}

pub struct TestServer {
    pub app: &'static AppState,
    directories: Vec<PathBuf>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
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
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
        let directories: Vec<PathBuf> = (0..pool_count * DRIVES).map(|drive| std::env::temp_dir().join(format!("s3lite-api-{tag}-{}-{nanos}-{drive}", std::process::id()))).collect();
        for directory in &directories {
            std::fs::create_dir_all(directory).unwrap();
        }
        let app: &'static AppState = Box::leak(Box::new(AppState::new()));
        app.rt.is_cicd.store(true, Ordering::SeqCst);
        app.rt.is_erasure.store(true, Ordering::SeqCst);
        let paths: Vec<String> = directories.iter().map(|directory| directory.to_str().unwrap().to_string()).collect();
        let layouts: Vec<PoolDisksLayout> = paths.chunks(DRIVES).map(|pool| PoolDisksLayout { cmdline: pool.join(" "), layout: vec![pool.to_vec()] }).collect();
        let (pools, _) = create_server_endpoints("127.0.0.1:9000", &layouts, false, &EndpointCtx::default()).expect("endpoints");
        *app.rt.endpoints.write() = pools.clone();
        let credentials = auth::Credentials { access_key: ROOT_ACCESS_KEY.into(), secret_key: ROOT_SECRET_KEY.into(), ..Default::default() };
        *app.iam.active_cred.write() = credentials;
        wire(app);
        let ctx = Ctx::background();
        let parts = new_erasure_server_pools(&ctx, pools, ObjectLayerDeps::from_state(app)).await.expect("object layer");
        let objects = parts.install(app);
        tokio::time::timeout(Duration::from_secs(120), initialize(app, &ctx, objects)).await.expect("the services of the server did not come up in two minutes");
        TestServer { app, directories }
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
    pub fn internode_token(&self) -> String {
        authenticate_node(ROOT_ACCESS_KEY, ROOT_SECRET_KEY).expect("token")
    }

    /// A signed call as the root user.
    pub fn call<'a>(&self, method: &'a str, path_and_query: &'a str) -> Call<'a> {
        Call { method, path_and_query, body: Vec::new(), credentials: (ROOT_ACCESS_KEY, ROOT_SECRET_KEY, ""), service: "s3", content_type: None }
    }

    /// Sends the call through the admin router.
    pub async fn send(&self, call: Call<'_>) -> Reply {
        let request = signed_request(call);
        let response = admin_routes(self.app).oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        let body = axum::body::to_bytes(body, 64 << 20).await.unwrap();
        Reply { status: parts.status.as_u16(), body }
    }

    /// Sends the call through the STS router (`POST /` of the S3 endpoint).
    pub async fn send_sts(&self, call: Call<'_>) -> Reply {
        let (router, _) = sts_routes(self.app);
        let response = router.oneshot(signed_request(call)).await.unwrap();
        let (parts, body) = response.into_parts();
        let body = axum::body::to_bytes(body, 64 << 20).await.unwrap();
        Reply { status: parts.status.as_u16(), body }
    }

    /// Sends an unsigned form to the STS router, the way the web identity, LDAP and certificate logins call it.
    pub async fn send_unsigned_sts(&self, form: &str) -> Reply {
        let (router, _) = sts_routes(self.app);
        let request = http::Request::builder().method("POST").uri("/").header("host", "127.0.0.1:9000").header("content-type", "application/x-www-form-urlencoded").body(Body::from(form.to_string())).unwrap();
        let response = router.oneshot(request).await.unwrap();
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

    pub async fn post(&self, path: &str, body: impl Into<Vec<u8>>) -> Reply {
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
    pub fn for_service(mut self, service: &'a str, content_type: &'a str) -> Call<'a> {
        self.service = service;
        self.content_type = Some(content_type);
        self
    }

    pub fn as_user(mut self, access_key: &'a str, secret_key: &'a str) -> Call<'a> {
        self.credentials = (access_key, secret_key, "");
        self
    }

    pub fn with_session_token(mut self, access_key: &'a str, secret_key: &'a str, token: &'a str) -> Call<'a> {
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
    init_help(&app.rt);
    metacache_of(app);
    *app.notify.notification_sys.write() = Some(Arc::new(new_notification_sys(app.rt.endpoints.read().clone(), app)));
    *app.notify.event_notifier.write() = Some(Arc::new(new_event_notifier(&ctx, app)));
    *app.buckets.bucket_metadata_sys.write() = Some(Arc::new(new_bucket_metadata_sys(app)));
    *app.repl.bucket_monitor.write() = Some(crate::internal::bucket::bandwidth::new_monitor(ctx.to_token(), 1));
    *app.cfg.config_sys.write() = Some(Arc::new(new_config_sys_with(app)));
    *app.iam.iam_sys.write() = Some(Arc::new(new_iam_sys_with(AuthCtx::of(app))));
    *app.buckets.policy_sys.write() = Some(Arc::new(new_policy_sys_over(&app.buckets.bucket_metadata_sys)));
    *app.ilm.lifecycle_sys.write() = Some(Arc::from(new_lifecycle_sys_over(&app.buckets.bucket_metadata_sys, &app.tele, &app.rt)));
    *app.buckets.bucket_sse_config_sys.write() = Some(Arc::from(new_bucket_sse_config_sys(&app.buckets.bucket_metadata_sys)));
    *app.buckets.bucket_object_lock_sys.write() = Some(Arc::new(new_bucket_object_lock_sys_over(&app.buckets.bucket_metadata_sys)));
    *app.buckets.bucket_quota_sys.write() = Some(Arc::new(new_bucket_quota_sys_over(&app.buckets.bucket_metadata_sys, app.buckets.bucket_storage_cache.clone(), &app.infra)));
    *app.buckets.bucket_versioning_sys.write() = Some(Arc::new(new_bucket_versioning_sys_over(&app.buckets.bucket_metadata_sys, &app.rt)));
    init_metrics_resource(app);
    init_metrics_v2(app);
    *app.tele.console_sys.write() = Some(new_console_logger(&ctx, Box::new(std::io::sink())));
    app.repl.site_replication_sys.set_deps(SrDeps::of(app));
    *app.repl.bucket_target_sys.write() = Some(new_bucket_target_sys(GLOBAL_CONTEXT.clone(), app));
    *app.tiers.tier_config_mgr.write() = Some(Arc::new(new_tier_config_mgr(app)));
    *app.ilm.transition_state.write() = Some(new_transition_state(GLOBAL_CONTEXT.clone(), app));
    *app.repl.site_resync_metrics.write() = Some(new_site_resync_metrics(&app.repl, &app.infra, &GLOBAL_CONTEXT));
}

/// The stages of the boot after the object layer exists: configuration, IAM, bucket metadata, tiers, site replication.
async fn initialize(app: &'static AppState, ctx: &Ctx, objects: Arc<dyn ObjectLayer>) {
    let config_sys = app.cfg.config_sys.read().clone().unwrap();
    config_sys.initialize(Some(&*objects)).await.expect("config");
    let iam_sys = app.iam.iam_sys.read().clone().unwrap();
    iam_sys.initialize(ctx, objects.clone(), None, Duration::from_secs(3600)).await;
    let bucket_metadata_sys = app.buckets.bucket_metadata_sys.read().clone().unwrap();
    let _ = bucket_metadata_sys.initialize(ctx, Vec::new(), Some(objects.clone())).await;
    let tiers = app.tiers.tier_config_mgr.read().clone().unwrap();
    let _ = tiers.initialize(ctx, objects.clone()).await;
    app.batch.batch_job_pool.store(Some(new_batch_job_pool(GLOBAL_CONTEXT.clone(), objects.clone(), 100, app)));
    init_background_replication(app, GLOBAL_CONTEXT.clone(), objects.clone());
    let _ = Arc::clone(&app.repl.site_replication_sys).initialize(ctx, objects).await;
}
