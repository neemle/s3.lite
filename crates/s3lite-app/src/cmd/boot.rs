//! The boot sequence of the server (`serverMain` of the Go port) as explicit stages. `build` runs S0-S14 (signals, logger,
//! environment and command line, `RuntimeInfo`, KMS, root credentials, service shells, grids, the HTTP listener) and
//! returns an [`AppRunner`]; `AppRunner::run` runs S15-S21 (object layer, quorum, config, IAM,
//! background services, the internal S3 client) and then waits for the termination signal. The stage numbers are those
//! of the AppState design (spec node ad933013): the order is the Go order, it encodes real constraints (the HTTP listener
//! is up before the object layer exists; services are shells until `Init(objAPI)`).
//!
//! Every stage takes the process state explicitly ([`App`]); nothing below `main` reaches for a process-wide accessor.
#![warn(unused_must_use)]
use super::*;
use parking_lot::Mutex as PLMutex;
use s3lite_api::internal::auth;
use s3lite_api::internal::color;
use s3lite_api::internal::config;
use s3lite_api::internal::config::api;
use s3lite_api::internal::http as xhttp;
use s3lite_api::internal::logger;
use s3lite_api::pkg::certs;
use s3lite_api::pkg::env;
use s3lite_api::prelude::*;
use s3lite_api::s3_client as s3c;
use s3lite_api::s3_client::pkg::credentials;
use s3lite_ctx::Ctx;
use s3lite_rt::supervisor::spawn_supervised;
use s3lite_services::first_start::spec::BootstrapSpec;
use sha2::{Digest, Sha256};
use std::sync::atomic::Ordering;

type Obj = Arc<dyn ObjectLayer>;
type Warnings = Arc<PLMutex<Vec<String>>>;

/// What the process was started with: the parsed `server` sub-command (flags and endpoint arguments).
pub(crate) struct BootArgs<'a> {
    pub server: &'a StartArgs,
}

/// The booted server before the object layer exists (S0-S14); [`AppRunner::run`] performs S15-S21.
pub(crate) struct AppRunner {
    app: App,
    warnings: Warnings,
    env_bootstrap: Option<BootstrapSpec>,
}

/// Stages S0-S14: everything up to and including the HTTP listener (the object layer does not exist yet).
pub async fn build(app: App, args: BootArgs<'_>) -> AppRunner {
    let warnings: Warnings = Arc::new(PLMutex::new(Vec::new()));
    let handles = RootHandles::default();
    start_signals(app, &handles);
    let env_bootstrap = boot_configuration(app, args.server, &handles).await;
    boot_listener(app, &warnings).await;
    AppRunner { app, warnings, env_bootstrap }
}

/// Stages S1-S7: the logger, the environment and arguments, the self tests, the KMS and the root credentials; the
/// bootstrap spec the environment asks for on the first start.
async fn boot_configuration(app: App, server: &StartArgs, handles: &RootHandles) -> Option<BootstrapSpec> {
    init_console_logger(app, server, handles).await;
    handle_env_and_args(app, server).await;
    run_self_tests(app).await;
    bootstrap_trace(app, "handleKMSConfig", handle_kms_config(app)).await;
    init_root_credentials(app).await;
    first_start_spec(app)
}

/// Stages S8-S14: the subsystems, the host, the grids and the HTTP listener.
async fn boot_listener(app: App, warnings: &Warnings) {
    init_subsystems(app).await;
    check_tls_consistency(app);
    let get_cert = app.rt.tls_certs.read().clone().map(|tls_certs| tls_certs.get_certificate());
    prepare_host(app, warnings).await;
    init_grids(app).await;
    configure_server(app, get_cert).await;
    verify_system_config(app).await;
    freeze_for_sync_boot(app).await;
}

impl AppRunner {
    /// Stages S15-S21; returns when a termination signal arrives.
    pub async fn run(self) {
        let AppRunner { app, warnings, env_bootstrap } = self;
        let new_object = new_object_layer(app).await;
        set_node_names_hex(app);
        wait_for_quorum(app, &new_object).await;
        let error = init_server_config(app, &new_object, &warnings).await;
        warn_default_credentials(app, &warnings);
        spawn_iam(app, new_object.clone(), env_bootstrap);
        spawn_background_init(app, new_object.clone(), warnings, error);
        init_server_client(app).await;
        spawn_supervised("resource metrics collection", GLOBAL_CONTEXT.to_token(), move || async move {
            bootstrap_trace(app, "startResourceMetricsCollection", async { collect_resource_metrics_every(app, &GLOBAL_CONTEXT, RESOURCE_METRICS_COLLECTION_INTERVAL).await }).await
        });
        // Add User-Agent to differentiate the requests.
        app.rt.srv_client.read().as_ref().unwrap().set_app_info("s3lite-perf-test", RELEASE_TAG);
        print_debug_environment();
        let _ = crate::cmd::signals::sd_notify::notify(&[crate::cmd::signals::sd_notify::NotifyState::Ready]);
        let _ = app.life.os_signal_ch.1.lock().await.recv().await;
    }
}

// ---------------------------------------------------------------------------------------------------------------- S0-S4

/// S0: the OS signal listener (signal.Notify(globalOSSignalCh, ...)) and the supervised signal handler.
fn start_signals(app: App, handles: &RootHandles) {
    tokio::spawn(listen_os_signals(app));
    let handles = handles.clone();
    spawn_supervised("signal handler", GLOBAL_CONTEXT.to_token(), move || handle_signals(app, handles.clone()));
}

async fn listen_os_signals(app: App) {
    use tokio::signal::unix::{signal, SignalKind};
    let mut sigint = signal(SignalKind::interrupt()).unwrap();
    let mut sigterm = signal(SignalKind::terminate()).unwrap();
    let mut sigquit = signal(SignalKind::quit()).unwrap();
    // Go leaves SIGHUP at its default action (the process dies, exit status 129). As PID 1 of a container the
    // kernel drops signals that have no handler, so there SIGHUP must be turned into the same exit. Elsewhere
    // the default action (or a `nohup` SIG_IGN) stays untouched.
    if std::process::id() == 1 {
        tokio::spawn(exit_on_sighup());
    }
    loop {
        let signal_number = tokio::select! {
            _ = sigint.recv() => 2,
            _ = sigterm.recv() => 15,
            _ = sigquit.recv() => 3,
        };
        let _ = app.life.os_signal_ch.0.try_send(signal_number);
    }
}

async fn exit_on_sighup() {
    use tokio::signal::unix::{signal, SignalKind};
    let mut sighup = signal(SignalKind::hangup()).unwrap();
    // With TLS certificates loaded, certs.Manager.ReloadOnSignal(SIGHUP) takes the signal: reload, no exit.
    while sighup.recv().await.is_some() {
        if !s3lite_api::pkg::certs::sighup_reloads_certs() {
            std::process::exit(128 + 1);
        }
    }
}

/// S1: the console logger (log rotation output) and its system target.
async fn init_console_logger(app: App, ctx: &StartArgs, handles: &RootHandles) {
    bootstrap_trace(app, "newConsoleLogger", async {
        let output = initialize_log_rotate(ctx);
        match &output {
            Ok(output) => {
                *logger::OUTPUT.lock() = Box::new(WriteCloserWriter(output.clone()));
                *app.tele.console_sys.write() = Some(new_console_logger(&GLOBAL_CONTEXT, Box::new(WriteCloserWriter(output.clone()))));
                handles.set_logger_output(Some(output.clone()));
            }
            Err(_) => {
                *logger::OUTPUT.lock() = Box::new(std::io::stderr());
                *app.tele.console_sys.write() = Some(new_console_logger(&GLOBAL_CONTEXT, Box::new(std::io::stderr())));
            }
        }
        let _ = logger::add_system_target(&GLOBAL_CONTEXT, app.tele.console_sys.read().clone().unwrap()).await;

        // Set node name, only set for distributed setup.
        let named = app.tele.console_sys.read().as_ref().unwrap().set_node_name(&app.rt);
        logger::fatal_if(named.err().as_ref(), "Unable to start console logging subsystem", &[]);
        if let Err(error) = &output {
            // We can only log here since we need globalConsoleSys initialized
            logger::log_fatal(error, "invalid --logrorate-dir option", &[]);
        }
    }).await;
}

/// S2-S4: environment files, early and regular environment variables, the command line (disk layout, endpoints, TLS)
/// and the DNS cache.
async fn handle_env_and_args(app: App, ctx: &StartArgs) {
    // Always load ENV variables from files first.
    let file_keys = load_env_vars_from_files();
    warn_legacy_env_names(&file_keys);
    // Handle early server environment vars
    server_handle_early_env_vars(app);

    // Handle all server command args and build the disks layout
    bootstrap_trace(app, "serverHandleCmdArgs", async {
        let error = build_server_ctxt(ctx, &mut app.rt.server_ctxt.write());
        logger::fatal_if(error.as_ref().err(), "Unable to prepare the list of endpoints", &[]);

        server_handle_cmd_args(app, app.rt.server_ctxt.read().clone());
    }).await;

    // DNS cache subsystem to reduce outgoing DNS requests
    run_dns_cache(ctx);
    // Handle all server environment vars.
    server_handle_env_vars(app).await;
}

// ---------------------------------------------------------------------------------------------------------------- S5-S9

/// S5: self-tests of the bitrot, erasure and compression implementations.
async fn run_self_tests(app: App) {
    bootstrap_trace(app, "selftests", async {
        for outcome in [bitrot_self_test(), erasure_self_test()] {
            if let Err(error) = outcome {
                logger::log_fatal(anyhow::Error::new(SelfTestError::Failure), error.to_string(), &[]);
            }
        }
        compress_self_test().await;
    }).await;
}

/// S7: the root credentials from the environment (or generated), and the internode token derived from them.
async fn init_root_credentials(app: App) {
    bootstrap_trace(app, "rootCredentials", async {
        let mut credentials = load_root_credentials(app);
        if !credentials.is_valid() && (env::get_value(api::ENV_API_ROOT_ACCESS, config::ENABLE_ON) == config::ENABLE_OFF) {
            // Generate KMS based credentials if root access is disabled
            // and no ENV is set.
            credentials = auto_generate_root_credentials(app).await;
        }

        if !credentials.is_valid() {
            credentials = auth::default_credentials();
        }

        match authenticate_node(&credentials.access_key, &credentials.secret_key) {
            Ok(token) => {
                *app.iam.node_auth_token.write() = token;
            }
            Err(error) => {
                logger::log_fatal(&error, "Unable to generate internode credentials", &[]);
            }
        }

        *app.iam.active_cred.write() = credentials;
    }).await;
}

/// First-start bootstrap (DOS-81): validate S3LITE_DEFAULT_BUCKETS / S3LITE_DEFAULT_ACCESS_KEY / _SECRET_KEY now so a bad
/// value fails the startup, and hold S3 requests until the buckets and the key exist (released by `run`).
fn first_start_spec(app: App) -> Option<BootstrapSpec> {
    let spec = s3lite_services::first_start::server::spec_from_process_env(&app.iam.active_cred.read().access_key).unwrap_or_else(|error| fatal_first_start(&error));
    if spec.is_some() {
        app.life.freeze_services();
    }
    spec
}

/// An invalid or failed first-start bootstrap aborts the startup with the reason.
fn fatal_first_start(error: &Error) -> ! {
    logger::log_fatal(error, "Invalid first-start bootstrap configuration", &[]);
    std::process::exit(1)
}

/// S8-S9: the help registry and the service shells (`wire`).
async fn init_subsystems(app: App) {
    bootstrap_trace(app, "initHelp", async { init_help(&app.rt); }).await;
    bootstrap_trace(app, "initAllSubsystems", async {
        wire(app, GLOBAL_CONTEXT.clone());
    }).await;
}

// --------------------------------------------------------------------------------------------------------------- S10-S14

/// S10: a distributed setup needs certificates exactly when its endpoints are HTTPS.
fn check_tls_consistency(app: App) {
    if !app.rt.is_dist_erasure.load(Ordering::SeqCst) {
        return;
    }
    let https = app.rt.endpoints.read().https();
    let tls = app.rt.is_tls.load(Ordering::SeqCst);
    if https && !tls {
        logger::log_fatal(&Error::from(config::err_no_certs_and_https_endpoints(None)), "Unable to start the server", &[]);
    }
    if !https && tls {
        logger::log_fatal(&Error::from(config::err_certs_and_http_endpoints(None)), "Unable to start the server", &[]);
    }
}

/// S10: system resource limits and the warnings about the host (kernel, processors).
async fn prepare_host(app: App, warnings: &Warnings) {
    // Set system resources to maximum.
    bootstrap_trace(app, "setMaxResources", async {
        let _ = set_max_resources(&app.rt.server_ctxt.read());
    }).await;

    // Verify kernel release and version.
    if old_linux() {
        warnings.lock().push(color::yellow_bold("Detected a Linux kernel older than 4.0; s3.lite recommends kernel 4.x or newer to avoid known performance problems"));
    }

    // runtime.GOMAXPROCS(0) / runtime.NumCPU()
    let cpu_procs = std::thread::available_parallelism().map(std::num::NonZero::get).unwrap_or(1);
    let max_procs = cpu_procs;
    if max_procs < cpu_procs {
        warnings.lock().push(color::yellow_bold(&format!("Detected GOMAXPROCS({max_procs}) < NumCPU({cpu_procs}); provide all processors to s3.lite for optimal performance")));
    }
}

/// S11: the internode grid and the lock grid.
async fn init_grids(app: App) {
    bootstrap_trace(app, "initGrid", async {
        logger::fatal_if(init_global_grid(app, &GLOBAL_CONTEXT, &app.rt.endpoints.read()).await.err().as_ref(), "Unable to configure server grid RPC services", &[]);
    }).await;
    bootstrap_trace(app, "initLockGrid", async {
        logger::fatal_if(init_global_lock_grid(app, &GLOBAL_CONTEXT, &app.rt.endpoints.read()).await.err().as_ref(), "Unable to configure server lock grid RPC services", &[]);
    }).await;
}

/// S12: the router, the grid start gates and the HTTP(S) listener.
async fn configure_server(app: App, get_cert: Option<certs::GetCertificateFunc>) {
    bootstrap_trace(app, "configureServer", async {
        // The surfaces first: they register the internode handlers on the grids before the grids start.
        let (mut surfaces, management) = configure_surfaces(app, app.rt.endpoints.read().clone());
        // The management APIs share the S3 listener unless they got an address of their own.
        let admin_addr = app.rt.server_ctxt.read().admin_addr.clone();
        let admin_server = (!admin_addr.is_empty()).then(|| Arc::new(new_admin_server(app, admin_addr, management.clone(), get_cert.clone())));
        if admin_server.is_none() {
            surfaces.extend(management);
        }
        // Allow grid to start after registering all services.
        app.infra.grid_start.cancel(); // close(globalGridStart)
        app.infra.lock_grid_start.cancel(); // close(globalLockGridStart)

        let http_server = Arc::new(new_http_server(app, surfaces, get_cert, true));
        tokio::spawn(serve_http(app, http_server.clone()));
        set_http_server(app, Some(http_server));
        if let Some(admin_server) = admin_server {
            tokio::spawn(serve_http(app, admin_server));
        }
    }).await;
}

/// The listener of the management APIs (admin, KMS) when they have an address of their own: no S3 on it.
fn new_admin_server(app: App, address: String, surfaces: Vec<xhttp::Surface>, get_cert: Option<certs::GetCertificateFunc>) -> xhttp::Server {
    let mut server = new_http_server(app, surfaces, get_cert, false);
    server.addrs = vec![address];
    server
}

/// The HTTP/1 listener preserves absolute header deadlines and renews the body read/write idle limits, so transfers may
/// outlast IdleTimeout.
fn new_http_server(app: App, surfaces: Vec<xhttp::Surface>, get_cert: Option<certs::GetCertificateFunc>, s3: bool) -> xhttp::Server {
    let mut http_server = xhttp::new_server(get_server_listen_addrs(app));
    let idle_timeout = app.rt.server_ctxt.read().idle_timeout;
    let read_header_timeout = app.rt.server_ctxt.read().read_header_timeout;
    http_server
        .use_fallback(xhttp::not_found_fallback())
        .use_surfaces(surfaces)
        .use_tls_config(new_tls_config(get_cert))
        .use_idle_timeout(idle_timeout)
        .use_read_timeout(idle_timeout)
        .use_write_timeout(idle_timeout)
        .use_read_header_timeout(read_header_timeout)
        .use_base_context(&GLOBAL_CONTEXT.clone())
        .use_custom_logger(Arc::new(|_: &str| {})) // Turn-off random logging by Go stdlib: log.New(io.Discard, "", 0)
        .use_source_trust(Arc::new(s3lite_http::internal::handlers::SourceTrust::from_env().0))
        .use_tcp_options(app.rt.tcp_options.read().clone());

    http_server.tcp_options.trace = Some(Arc::new(move |message: &str| bootstrap_trace_msg(app, message)));
    if s3 {
        install_s3s_front(app, &mut http_server);
    }
    http_server
}

/// The S3 surface is answered by the s3s service: it takes every request that no surface claimed.
fn install_s3s_front(app: App, http_server: &mut xhttp::Server) {
    http_server.use_front_service(s3lite_s3_api::front(app));
}

/// Serves until the listener ends; a listener error is sent to the signal handler, which shuts the process down.
async fn serve_http(app: App, http_server: Arc<xhttp::Server>) {
    let serve_fn = http_server.initialize(&GLOBAL_CONTEXT, |listen_addr: &str, err: &Error| {
        boot_log_if(&GLOBAL_CONTEXT, Some(&anyhow!("Unable to listen on `{listen_addr}`: {err}")), &[]);
    }).await;
    let serve_fn = match serve_fn {
        Ok(f) => f,
        Err(err) => {
            let _ = app.life.http_server_error_ch.0.send(err);
            return;
        }
    };
    if let Err(error) = serve_fn().await {
        let _ = app.life.http_server_error_ch.0.send(error);
    }
}

/// S13: in a distributed setup, validate the setup and configuration against the peers.
async fn verify_system_config(app: App) {
    if !app.rt.is_dist_erasure.load(Ordering::SeqCst) {
        return;
    }
    bootstrap_trace(app, "verifying system configuration", async {
        if let Err(error) = verify_server_system_config(app, &GLOBAL_CONTEXT, &app.rt.endpoints.read(), app.infra.grid.load_full().as_ref().unwrap()).await {
            logger::log_fatal(&error, "Unable to start the server", &[]);
        }
    }).await;
}

/// S14: freeze the services until the bucket notification subsystem gets initialized (S3LITE_SYNC_BOOT).
async fn freeze_for_sync_boot(app: App) {
    if app.rt.enable_sync_boot.load(Ordering::SeqCst) {
        bootstrap_trace(app, "freezeServices", async { app.life.freeze_services(); }).await;
    }
}

// --------------------------------------------------------------------------------------------------------------- S15-S18

/// S15: the object layer over the configured endpoints (fatal on error).
async fn new_object_layer(app: App) -> Obj {
    bootstrap_trace(app, "newObjectLayer", async {
        match create_object_layer(app, &GLOBAL_CONTEXT, app.rt.endpoints.read().clone()).await {
            Ok(object_layer) => object_layer,
            Err(error) => {
                log_fatal_errs(&error, &Endpoint::default(), true);
                unreachable!()
            }
        }
    }).await
}

/// S16: the hashed node names (deployment id known now).
fn set_node_names_hex(app: App) {
    for n in app.rt.nodes.read().iter() {
        let mut node_name = n.host.clone();
        if n.is_local {
            node_name = app.rt.local_node_name.read().clone();
        }
        let node_name_sum = Sha256::digest((node_name + &app.rt.deployment_id()).as_bytes());
        app.rt.node_names_hex.write().insert(hex::encode(node_name_sum), ());
    }
}

/// S17: wait until the object layer reports read quorum.
async fn wait_for_quorum(app: App, new_object: &Obj) {
    bootstrap_trace(app, "waitForQuorum", async {
        let mut result = new_object.health(&Ctx::background(), HealthOptions { no_logging: true, ..Default::default() }).await;
        while !result.healthy_read {
            let duration = Duration::from_secs_f64(rand::random::<f64>());
            logger::info("Waiting for quorum READ healthcheck to succeed retrying in %s.. possible cause unhealthy sets", &[&format!("{duration:?}")]);
            logger::info(&result.string(), &[]);
            tokio::time::sleep(duration).await;
            result = new_object.health(&Ctx::background(), HealthOptions { no_logging: true, ..Default::default() }).await;
        }
    }).await;
}

/// S18: load the server configuration from the object layer; a retriable failure is returned for the startup banner.
async fn init_server_config(app: App, new_object: &Obj, warnings: &Warnings) -> Option<Error> {
    let err = bootstrap_trace(app, "initServerConfig", async {
        let mut err: Option<Error> = None;
        if let Err(error) = initialize_server_config(app, GLOBAL_CONTEXT.clone(), new_object.clone()).await {
            err = Some(config_init_failure(error));
        }
        err
    }).await;
    if !app.rt.server_ctxt.read().strict_s3_compat {
        warnings.lock().push(color::yellow_bold("Strict AWS S3 compatible incoming PUT, POST content payload validation is turned off, caution is advised do not use in production"));
    }
    err
}

/// A config error that is the user's to fix ends the server; anything else is logged and carried on.
fn config_init_failure(error: Error) -> Error {
    // For any config error, we don't need to drop into safe-mode
    // instead its a user error and should be fixed by user.
    if fatal_server_config_error(&error) {
        logger::fatal_if(Some(&error), "Unable to initialize the server", &[]);
    }

    // If context was canceled
    if logger::errors_is_msg(&error, "context canceled") {
        logger::fatal_if(Some(&error), "Server startup canceled upon user request", &[]);
    }

    boot_log_if(&GLOBAL_CONTEXT, Some(&error), &[]);
    error
}

fn warn_default_credentials(app: App, warnings: &Warnings) {
    if app.iam.active_cred.read().equal(&auth::default_credentials()) {
        let message = format!("Detected default credentials '{}', we recommend that you change these values with 'S3LITE_ROOT_USER' and 'S3LITE_ROOT_PASSWORD' environment variables",
            app.iam.active_cred.read());
        warnings.lock().push(color::yellow_bold(&message));
    }
}

// --------------------------------------------------------------------------------------------------------------- S19-S21

/// S19: users, credentials and policies in the background right after the config has initialized.
fn spawn_iam(app: App, new_object: Obj, env_bootstrap: Option<BootstrapSpec>) {
    tokio::spawn(async move {
        init_iam(app, &new_object, env_bootstrap).await;
    });
}

async fn init_iam(app: App, new_object: &Obj, env_bootstrap: Option<BootstrapSpec>) {
    bootstrap_trace(app, "globalIAMSys.Init", async {
        let iam_sys = app.iam.iam_sys.read().clone().unwrap();
        let etcd_cli = app.cfg.etcd_client.read().clone();
        iam_sys.initialize(&GLOBAL_CONTEXT, new_object.clone(), etcd_cli, GLOBAL_REFRESH_IAM_INTERVAL).await;
    }).await;

    // Apply the first-start bootstrap (DOS-81) once IAM is initialised, then release the held S3 requests.
    if let Some(spec) = env_bootstrap {
        bootstrap_trace(app, "envBootstrap", async {
            let iam_sys = app.iam.iam_sys.read().clone().unwrap();
            let env = s3lite_services::first_start::server::BootstrapEnv::of(app);
            if let Err(error) = s3lite_services::first_start::server::run_server_bootstrap(&spec, new_object.clone(), iam_sys, env).await {
                fatal_first_start(&error);
            }
        }).await;
        app.life.unfreeze_services();
    }
}

/// S20: scanner, replication, ILM, tiers, bucket metadata, site replication, batch jobs; then the startup banner.
fn spawn_background_init(app: App, new_object: Obj, warnings: Warnings, err: Option<Error>) {
    tokio::spawn(async move {
        let sync_boot_warning = sync_boot_warning_timer(app, &warnings);
        init_background_services(app, &new_object).await;
        let buckets = list_buckets_for_init(app, &new_object).await;
        init_bucket_services(app, &new_object, &buckets).await;
        init_batch_jobs(app, &new_object).await;

        // Prints the formatted startup message, if err is not nil then it prints additional information as well.
        print_startup_message(app, get_api_endpoints(app), err);
        print_warnings(app, &new_object, &warnings);

        // deferred (reverse order): t.Stop(); bootstrapTrace(app, "unfreezeServices", unfreezeServices)
        if let Some(token) = sync_boot_warning {
            token.abort();
        }
        if app.rt.enable_sync_boot.load(Ordering::SeqCst) {
            bootstrap_trace(app, "unfreezeServices", async { app.life.unfreeze_services(); }).await;
        }
    });
}

/// With S3LITE_SYNC_BOOT the APIs stay frozen until the config subsystem is up; warn after five minutes.
fn sync_boot_warning_timer(app: App, warnings: &Warnings) -> Option<tokio::task::JoinHandle<()>> {
    if !app.rt.enable_sync_boot.load(Ordering::SeqCst) {
        return None;
    }
    let warnings = warnings.clone();
    Some(tokio::spawn(async move {
        tokio::time::sleep(Duration::from_mins(5)).await;
        warnings.lock().push(
            color::yellow_bold("- Initializing the config subsystem is taking longer than 5 minutes. Please remove 'S3LITE_SYNC_BOOT=on' to not freeze the APIs"));
    }))
}

/// Data scanner, background replication, the ILM worker pool, transition state and tier configuration.
async fn init_background_services(app: App, new_object: &Obj) {
    bootstrap_trace(app, "initDataScanner", async {
        let scanner_mode = env::get_value("_S3LITE_SCANNER", config::ENABLE_ON);
        if scanner_mode == config::ENABLE_ON {
            init_data_scanner(ScannerService::of(app), GLOBAL_CONTEXT.clone(), new_object.clone());
        }
    }).await;

    bootstrap_trace(app, "initBackgroundReplication", async {
        init_background_replication(app, GLOBAL_CONTEXT.clone(), new_object.clone());
    }).await;

    bootstrap_trace(app, "initBackgroundExpiry", async {
        init_background_expiry(app, GLOBAL_CONTEXT.clone(), new_object.clone());
    }).await;

    bootstrap_trace(app, "globalTransitionState.Init", async {
        app.ilm.transition_state.read().clone().unwrap().initialize(new_object.clone());
    }).await;

    spawn_tier_config_init(app, new_object.clone());
}

/// Initialize the transition tier configuration manager (in the background).
fn spawn_tier_config_init(app: App, new_object: Obj) {
    tokio::spawn(async move {
        bootstrap_trace(app, "globalTierConfigMgr.Init", async {
            let mgr = app.tiers.tier_config_mgr.read().clone().unwrap();
            if let Err(error) = mgr.initialize(&GLOBAL_CONTEXT, new_object.clone()).await {
                boot_log_if(&GLOBAL_CONTEXT, Some(&error), &[]);
            }
        }).await;
    });
}

/// Initialize the bucket notification targets, then list the buckets for the bucket-bound services.
async fn list_buckets_for_init(app: App, new_object: &Obj) -> Vec<String> {
    bootstrap_trace(app, "initBucketTargets", async {
        let event_notifier = app.notify.event_notifier.read().clone().unwrap();
        let init_result = event_notifier.init_bucket_targets();
        boot_log_if(&GLOBAL_CONTEXT, init_result.as_ref().err(), &[]);
    }).await;

    // List buckets to initialize bucket metadata sub-sys.
    bootstrap_trace(app, "listBuckets", list_bucket_names(new_object)).await
}

/// The bucket names, retrying while the listing fails with a retriable error (an other error leaves the list empty).
async fn list_bucket_names(new_object: &Obj) -> Vec<String> {
    loop {
        let buckets_list = match new_object.list_buckets(&GLOBAL_CONTEXT, BucketOptions { no_metadata: true, ..Default::default() }).await {
            Ok(buckets) => buckets,
            Err(error) => {
                if config_retriable_errors(Some(&error)) {
                    logger::info("Waiting for list buckets to succeed to initialize buckets.. possible cause (%v)", &[&error]);
                    tokio::time::sleep(Duration::from_secs_f64(rand::random::<f64>())).await;
                    continue;
                }
                boot_log_if(&GLOBAL_CONTEXT, Some(&error.context("Unable to list buckets to initialize bucket metadata sub-system")), &[]);
                Vec::new()
            }
        };

        return buckets_list.iter().map(|buckets| buckets.name.clone()).collect();
    }
}

/// Bucket metadata, replication resync, site replication and the federator backend (all need the bucket list).
async fn init_bucket_services(app: App, new_object: &Obj, buckets: &[String]) {
    // Initialize bucket metadata sub-system.
    bootstrap_trace(app, "globalBucketMetadataSys.Init", async {
        let bucket_metadata_sys = app.buckets.bucket_metadata_sys.read().clone().unwrap();
        let _ = bucket_metadata_sys.initialize(&GLOBAL_CONTEXT, buckets.to_vec(), Some(new_object.clone())).await; // Go ignores the returned error
    }).await;

    // initialize replication resync state.
    bootstrap_trace(app, "initResync", async {
        let _ = app.repl.replication_pool.get_value().await.unwrap().init_resync(&GLOBAL_CONTEXT, buckets.to_vec(), Some(new_object.clone()));
    }).await;

    // Initialize site replication manager after bucket metadata
    bootstrap_trace(app, "globalSiteReplicationSys.Init", async {
        let _ = Arc::clone(&app.repl.site_replication_sys).initialize(&GLOBAL_CONTEXT, new_object.clone()).await;
    }).await;

    // Populate existing buckets to the etcd backend
    if app.cfg.dns_config.read().is_some() {
        // Background this operation.
        bootstrap_trace(app, "go initFederatorBackend", async {
            let buckets = buckets.to_vec();
            tokio::spawn(async move { init_federator_backend(app, buckets).await });
        }).await;
    }
}

/// Initialize the batch job pool and its metrics.
async fn init_batch_jobs(app: App, new_object: &Obj) {
    bootstrap_trace(app, "newBatchJobPool", async {
        app.batch.batch_job_pool.store(Some(new_batch_job_pool(GLOBAL_CONTEXT.clone(), new_object.clone(), 100, app)));
        *app.batch.batch_jobs_metrics.metrics.write() = HashMap::new(); // globalBatchJobsMetrics = batchJobMetrics{metrics: make(map[string]*batchJobInfo)}
        {
            let new_object = new_object.clone();
            tokio::spawn(async move { app.batch.batch_jobs_metrics.init(&GLOBAL_CONTEXT, &*new_object).await });
        }
        spawn_supervised("batch job metrics purge", GLOBAL_CONTEXT.to_token(), move || async move {
            app.batch.batch_jobs_metrics.purge_job_metrics(&GLOBAL_CONTEXT, &app.infra, BATCH_METRICS_PURGE_INTERVAL).await
        });
    }).await;
}

/// The warnings collected during boot, printed at the end of the startup banner so they are more noticeable.
fn print_warnings(app: App, new_object: &Obj, warnings: &Warnings) {
    if new_object.backend_info().standard_sc_parity == 0 && !app.rt.is_erasure_sd.load(Ordering::SeqCst) {
        warnings.lock().push(color::yellow_bold("The standard parity is set to 0. This can lead to data loss."));
    }

    for warn in warnings.lock().iter() {
        logger::warning(warn, &[]);
    }
}

/// S21: the internal S3 client of the server (signed with the root credentials, over the remote-target transport).
async fn init_server_client(app: App) {
    let mut region = app.cfg.site.read().region();
    if region == "" {
        region = "us-east-1".to_string();
    }
    bootstrap_trace(app, "globalSrvClient", async {
        let client_result = s3c::new(&app.rt.local_node_name.read(), s3c::Options {
            creds: credentials::new_static_v4(&app.iam.active_cred.read().access_key, &app.iam.active_cred.read().secret_key, ""),
            secure: app.rt.is_tls.load(Ordering::SeqCst),
            transport: app.repl.remote_target_transport.read().clone(),
            region: region.clone(),
            max_retries: s3c::NO_RETRIES,
            ..Default::default()
        });
        logger::fatal_if(client_result.as_ref().err(), "Unable to initialize the internal S3 client", &[]);
        *app.rt.srv_client.write() = client_result.ok().map(Arc::new);
    }).await;
}

/// With the server debug log on, print the environment (credentials excluded).
fn print_debug_environment() {
    if !*SERVER_DEBUG_LOG {
        return;
    }
    println!("== DEBUG Mode enabled ==");
    println!("Currently set environment settings:");
    let ks = vec![
        config::ENV_ACCESS_KEY,
        config::ENV_SECRET_KEY,
        config::ENV_ROOT_USER,
        config::ENV_ROOT_PASSWORD,
    ];
    for (k, value) in std::env::vars() {
        // Do not print sensitive creds in debug, under whichever spelling they are set.
        if ks.contains(&s3lite_kernel::pkg::envname::canonical(&k).as_ref()) {
            continue;
        }
        println!("{k}={value}");
    }
    println!("======");
}
