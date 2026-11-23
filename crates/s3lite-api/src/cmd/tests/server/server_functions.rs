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
use crate::cmd::tests::server::constants::{REGION, ROOT_ACCESS_KEY, ROOT_SECRET_KEY};
use crate::cmd::tests::server::call::Call;

/// The request of a call, signed with SigV4 for the service `s3`.
pub(super) fn signed_request(call: Call<'_>) -> http::Request<Body> {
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
pub(super) fn wire(app: &'static AppState) {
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
pub(in super::super) fn free_port() -> u16 {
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
pub(super) async fn listen_on(app: &'static AppState, address: &str, pools: EndpointServerPools) -> Arc<xhttp::Server> {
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
pub(super) async fn initialize(app: &'static AppState, ctx: &Ctx, objects: Arc<dyn ObjectLayer>, config_lines: &[String]) {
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
