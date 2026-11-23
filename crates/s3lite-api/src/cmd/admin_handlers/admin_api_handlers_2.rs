use crate::cmd::*;
use crate::prelude::*;
use s3lite_urlkit as url;
use crate::pkg::net as xnet;
use crate::pkg::policy;
use crate::cmd::rest_kit::{
    AdminCall, AdminErr, AdminResult, Frame, RestReq, StreamKind, StreamOut, chunk_frames,
    json_line, ok_json_line, pump, set_header, stream_reply,
};
use s3lite_time::Timestamp;
use crate::admin_types;
use crate::internal::{auth, dsync, grid, logger};
use chrono::{DateTime, Utc};
use s3lite_services::cmd::get_local_background_heal_status;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;
use bytes::Bytes;
use crate::domain::kernel::units;
use crate::admin_types::logger::log;
use std::sync::LazyLock;
use xxhash_rust::xxh3::xxh3_64;
use crate::s3_client::pkg::set;
use crate::cmd::admin_handlers::constants::{SPEED_TEST_BEAT, STATUS_FORBIDDEN, STATUS_INSUFFICIENT_STORAGE};
use crate::cmd::admin_handlers::params_heal::{drive_speed_test_opts, get_aggregated_background_heal_state, is_allowed_rw_access, net_perf_duration, object_speed_frames};
use crate::cmd::admin_handlers::object_perf::{cleanup_object_perf_bucket, console_log_kind, drive_speed_frames, extract_trace_options, get_server_info, make_object_perf_bucket, should_trace, spawn_console_encoder, validate_obj_perf_options};
use crate::cmd::admin_handlers::info_fetch::{fetch_health_info, health_deadline, health_info_frames, initial_health_info};
use crate::cmd::admin_handlers::perf_lock::PerfLock;
use crate::cmd::admin_handlers::object_speed_params::ObjectSpeedParams;

impl AdminAPIHandlers {
/// Takes the namespace lock `name` of the meta bucket for a speed test; the reply of the caller when it is not free.
    pub(crate) async fn perf_lock(&self, call: &AdminCall, object_api: &Arc<dyn ObjectLayer>, name: &str) -> std::result::Result<PerfLock, AdminErr> {
        let lock = object_api.new_ns_lock(object_api.sys_dirs().meta(), &[name]);
        match lock.get_lock(&call.ctx, &self.app.infra.operation_timeout).await {
            Ok(held) => Ok(PerfLock { lock, held }),
            Err(error) => Err(call.fail(to_api_error_code(&call.ctx, error))),
        }
    }

/// Freezes the S3 API of all nodes for a speed test; it is unfrozen as soon as the context ends.
    pub(crate) async fn freeze_s3(&self, ctx: &Ctx) {
        self.app.notify.notification_sys.service_freeze(ctx, true).await;
        let (ctx, app) = (ctx.clone(), self.app);
        tokio::spawn(async move {
            ctx.cancelled().await;
            app.notify.notification_sys.service_freeze(&ctx, false).await;
        });
    }

// BackgroundHealStatusHandler - GET /api/v1/heal-status
    pub async fn background_heal_status_handler(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::HEAL_ADMIN_ACTION).await?;
        let (state, error) = get_aggregated_background_heal_state(self.app, &call.ctx, Some(object_api)).await;
        error.map_err(|error| call.fail_err(&error))?;
        ok_json_line(&call, &state)
    }

// SitePerfHandler -  measures network throughput between site replicated setups
    pub(crate) async fn site_perf_handler(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::HEALTH_INFO_ADMIN_ACTION).await?;
        self.site_net_perf(&call, &object_api).await
    }

/// The network test between the sites, for a caller that is allowed it.
    pub(crate) async fn site_net_perf(&self, call: &AdminCall, object_api: &Arc<dyn ObjectLayer>) -> AdminResult {
        if !self.app.repl.site_replication_sys.is_enabled() {
            return Err(call.fail(ERR_NOT_IMPLEMENTED));
        }
        let _lock = self.perf_lock(call, object_api, "site-net-perf").await?;
        let duration = net_perf_duration(&call.form(PEER_REST_DURATION));
        // The cluster info of the site replication is always there: it is the state of this node.
        let results = self.app.repl.site_replication_sys.netperf(duration).await.expect("the cluster info of the site replication");
        ok_json_line(call, &results)
    }

// NetperfHandler - perform mesh style network throughput test
    pub(crate) async fn netperf_handler(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::HEALTH_INFO_ADMIN_ACTION).await?;
        if !self.host.node.is_dist_erasure() {
            return Err(call.fail(ERR_NOT_IMPLEMENTED));
        }
        let lock = self.perf_lock(&call, &object_api, "netperf").await?;
        let ctx = lock.ctx().child();
        let _cancel = scopeguard::guard(ctx.clone(), |ctx| ctx.cancel());
        // Freeze all incoming S3 API calls before running speedtest.
        self.freeze_s3(&ctx).await;
        let duration = net_perf_duration(&call.form(PEER_REST_DURATION));
        let results = self.app.notify.notification_sys.netperf(&ctx, duration).await;
        ok_json_line(&call, &admin_types::NetperfResult { node_results: results, ..Default::default() })
    }
}

impl AdminAPIHandlers {
/// Unless the root access is permitted for the speed test, the caller needs read and write access to its bucket.
    pub(super) async fn check_perf_bucket_access(&self, call: &AdminCall, creds: &auth::Credentials) -> std::result::Result<(), AdminErr> {
        if self.host.api.snapshot().permit_root_access() {
            return Ok(());
        }
        let (reader, wr) = is_allowed_rw_access(self.app, call, creds, GLOBAL_OBJECT_PERF_BUCKET).await;
        if reader && wr {
            return Ok(());
        }
        let message = format!("{} does not have read and write access to '{}' bucket", creds.access_key, GLOBAL_OBJECT_PERF_BUCKET);
        Err(call.fail_err(&anyhow::Error::from(AdminError { code: "XMinioSpeedtestInsufficientPermissions".to_string(), message: message, status_code: STATUS_FORBIDDEN })))
    }

/// Makes sure the cluster has the room for the test; the bucket of the test is created when the caller named none.
    /// Returns whether the bucket has to be removed when the test is over, and whether the test may tune its concurrency.
    pub(super) async fn prepare_object_speed_test(&self, call: &AdminCall, object_api: &Arc<dyn ObjectLayer>, params: &mut ObjectSpeedParams) -> std::result::Result<bool, AdminErr> {
        let storage_info = object_api.storage_info(&call.ctx, false).await;
        let (sufficient_capacity, can_autotune, capacity_err_msg) = validate_obj_perf_options(&call.ctx, &storage_info, params.concurrent, params.size, params.autotune);
        if !sufficient_capacity {
            return Err(call.fail_err(&anyhow::Error::from(AdminError { code: "XMinioSpeedtestInsufficientCapacity".to_string(), message: capacity_err_msg, status_code: STATUS_INSUFFICIENT_STORAGE })));
        }
        params.autotune &= can_autotune;
        if !params.bucket.is_empty() {
            return Ok(false);
        }
        params.bucket = GLOBAL_OBJECT_PERF_BUCKET.to_string();
        let bucket_exists = make_object_perf_bucket(self.app, &call.ctx, &**object_api, &params.bucket).await.map_err(|err| call.fail_api(to_api_error(&call.ctx, err)))?;
        Ok(!params.no_clear && !bucket_exists)
    }

// ObjectSpeedTestHandler - reports maximum speed of a cluster by performing PUT and
    // GET operations on the server, supports auto tuning by default by automatically
    // increasing concurrency and stopping when we have reached the limits on the
    // system.
    pub(crate) async fn object_speed_test_handler(&self, call: AdminCall) -> AdminResult {
        let (object_api, creds) = call.auth(policy::HEALTH_INFO_ADMIN_ACTION).await?;
        self.check_perf_bucket_access(&call, &creds).await?;
        let mut params = ObjectSpeedParams::parse(|key| call.form(key));
        let drop_perf_bucket = self.prepare_object_speed_test(&call, &object_api, &mut params).await?;
        let (api, app) = (*self, self.app);
        let cleanup = scopeguard::guard((object_api, params.bucket.clone(), params.no_clear), move |(object_api, bucket, no_clear)| {
            tokio::spawn(cleanup_object_perf_bucket(app, object_api, bucket, no_clear, drop_perf_bucket));
        });
        Ok(stream_reply(&call, StreamKind::JsonLines, move |out, ctx| async move {
            let _cleanup = cleanup;
            api.run_object_speed_test(&out, &ctx, params, creds).await;
        }))
    }

/// Freezes the S3 API and streams the results of the object speed test.
    pub(super) async fn run_object_speed_test(&self, out: &StreamOut, ctx: &Ctx, params: ObjectSpeedParams, creds: auth::Credentials) {
        self.freeze_s3(ctx).await;
        let results = object_speed_test(self.app, ctx, SpeedTestOpts {
            object_size: params.size as isize,
            concurrency_start: params.concurrent as isize,
            duration: params.duration,
            autotune: params.autotune,
            storage_class: params.storage_class,
            bucket_name: params.bucket,
            enable_sha256: params.enable_sha256,
            enable_multipart: params.enable_multipart,
            creds,
            ..Default::default()
        });
        pump(out, ctx, results, SPEED_TEST_BEAT, object_speed_frames()).await;
    }

// DriveSpeedtestHandler - reports throughput of drives available in the cluster
    pub(crate) async fn drive_speedtest_handler(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::HEALTH_INFO_ADMIN_ACTION).await?;
        let options = drive_speed_test_opts(|key| call.form(key));
        let api = *self;
        Ok(stream_reply(&call, StreamKind::JsonLines, move |out, ctx| async move {
            // Freeze all incoming S3 API calls before running speedtest.
            api.freeze_s3(&ctx).await;
            let results = api.app.notify.notification_sys.drive_speed_test(&ctx, options).await;
            pump(&out, &ctx, results, SPEED_TEST_BEAT, drive_speed_frames()).await;
        }))
    }
}

impl AdminAPIHandlers {
// TraceHandler - GET /api/v1/trace
    // ----------
    // The handler sends http trace to the connected HTTP client.
    pub(crate) async fn trace_handler(&self, call: AdminCall) -> AdminResult {
        // Validate request signature.
        let (_, admin_api_err) = check_admin_request_auth_with(&self.auth(), &call.ctx, &call.head, policy::TRACE_ADMIN_ACTION, "").await;
        if admin_api_err != ERR_NONE {
            return Err(call.fail(admin_api_err));
        }
        let (trace_opts, error) = extract_trace_options(|key| call.form(key));
        if error.is_err() {
            return Err(call.fail(ERR_INVALID_REQUEST));
        }
        // Trace Publisher and peer-trace-client uses nonblocking send and hence does not wait for slow receivers.
        // Keep 100k buffered channel.
        // If receiver cannot keep up with that we drop events.
        let (trace_tx, trace_ch) = mpsc::channel::<Vec<u8>>(100000);
        self.subscribe_trace(&call, &trace_opts, &trace_tx)?;
        // Publish bootstrap events that have already occurred before client could subscribe.
        if trace_opts.trace_types().includes(admin_types::TRACE_BOOTSTRAP) {
            let (ctx, app) = (call.ctx.clone(), self.app);
            tokio::spawn(async move { app.tele.bootstrap_tracer.publish(&ctx, &app.tele.trace) });
        }
        let (peers, _) = new_peer_rest_clients(&self.host.node.endpoints(), rpc_host_of(self.app));
        for peer in peers.iter() {
            peer.trace(call.ctx.clone(), trace_tx.clone(), trace_opts.clone());
        }
        Ok(stream_reply(&call, StreamKind::Event, move |out, ctx| async move {
            let _trace_tx = trace_tx;
            pump(&out, &ctx, trace_ch, Duration::from_secs(1), chunk_frames(b" ")).await;
        }))
    }

/// Subscribes the trace of this node for the request: what is traced goes to `traceTx` until the request ends.
    pub(super) fn subscribe_trace(&self, call: &AdminCall, options: &admin_types::ServiceTraceOpts, trace_tx: &mpsc::Sender<Vec<u8>>) -> std::result::Result<(), AdminErr> {
        let wanted = options.clone();
        let subscribe = crate::internal::pubsub::SubscribeJSONOpts {
            filter: Some(Arc::new(move |entry: &admin_types::TraceInfo| -> bool { should_trace(entry, &wanted) })),
            tracker: None,
            byte_buffer: Some(grid::get_byte_buffer),
        };
        self.app.tele.trace.subscribe_json(options.trace_types(), trace_tx.clone(), call.ctx.to_token().clone(), subscribe).map_err(|error| call.fail_err(&error))
    }

// The ConsoleLogHandler handler sends console logs to the connected HTTP client.
    pub(crate) async fn console_log_handler(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::CONSOLE_LOG_ADMIN_ACTION).await?;
        let node = call.form("node");
        // limit buffered console entries if client requested it.
        let limit_lines: i64 = call.form("limit").parse::<i64>().unwrap_or(10);
        let log_kind = console_log_kind(&call.form("logType"));
        let (log_tx, log_ch) = mpsc::channel::<log::Info>(1000);
        let (peers, _) = new_peer_rest_clients(&self.host.node.endpoints(), rpc_host_of(self.app));
        let (encoded_tx, encoded_ch) = mpsc::channel::<Vec<u8>>(1000 + peers.len() * 1000);
        let Some(console) = self.app.tele.console_sys.as_ref() else { return Err(call.fail(ERR_INTERNAL_ERROR)) };
        console.subscribe(log_tx, call.ctx.to_token().clone(), LogSubscription { node: &node, last: limit_lines as i32, log_kind, filter: None }).await.map_err(|error| call.fail_err(&error))?;
        // Convert local entries to JSON
        spawn_console_encoder(call.ctx.clone(), node.clone(), log_kind, log_ch, encoded_tx.clone());
        // Collect from matching peers
        for peer in peers.iter().filter(|peer| node.is_empty() || peer.host.name.eq_ignore_ascii_case(&node)) {
            peer.console_log(call.ctx.clone(), log_kind, encoded_tx.clone());
        }
        let mut response = stream_reply(&call, StreamKind::Event, move |out, ctx| async move {
            let _encoded_tx = encoded_tx;
            pump(&out, &ctx, encoded_ch, Duration::from_millis(500), chunk_frames(b" ")).await;
        });
        // Avoid reusing tcp connection if read timeout is hit
        // This is needed to make the request context end as expected in case of read timeout
        set_header(&mut response, "connection", "close");
        Ok(response)
    }
}

impl AdminAPIHandlers {
// HealthInfoHandler - GET /api/v1/health-info
    // ----------
    // Get server health info
    pub async fn health_info_handler(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::HEALTH_INFO_ADMIN_ACTION).await?;
        let deadline = health_deadline(&call.form("deadline")).map_err(|error| call.fail_err(&error))?;
        let ns_lock = object_api.new_ns_lock(object_api.sys_dirs().meta(), &["health-check-in-progress"]);
        // returns a locked lock
        let lkctx = ns_lock.get_lock(&call.ctx, &*new_dynamic_timeout(deadline, deadline)).await.map_err(|error| call.fail_err(&error))?;
        let query = url::parse_query(call.request.uri.query().unwrap_or_default()).unwrap_or_default();
        let app = self.app;
        Ok(stream_reply(&call, StreamKind::Event, move |out, ctx| async move {
            let health_ctx = lkctx.context().with_timeout(deadline);
            let _unlock = scopeguard::guard((ns_lock, lkctx), |(lock, held)| lock.unlock_exclusive(held));
            let _cancel = scopeguard::guard(health_ctx.clone(), |ctx| ctx.cancel());
            let (health_info_tx, health_info_ch) = mpsc::channel::<admin_types::HealthInfo>(1);
            fetch_health_info(app, health_ctx.clone(), object_api, query, (health_info_tx, initial_health_info(app.host_ports().node.deployment_id())));
            tokio::select! {
                () = pump(&out, &ctx, health_info_ch, Duration::from_secs(5), health_info_frames()) => {}
                () = health_ctx.cancelled() => {}
            }
        }))
    }
}

impl AdminAPIHandlers {
// ServerInfoHandler - GET /api/v1/info
    // ----------
    // Get server information, across nodes in a distributed setup.
    pub async fn server_info_handler(&self, call: AdminCall) -> AdminResult {
        call.auth_cred(policy::SERVER_INFO_ADMIN_ACTION).await?;
        let metrics = call.form(PEER_REST_METRICS) == "true";
        call.ok_json(&get_server_info(self.app, &call.ctx, true, metrics, Some(call.request.header("host"))).await)
    }
}
