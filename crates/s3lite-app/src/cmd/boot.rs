//! The boot sequence of the server (`serverMain` of the Go port) as explicit stages. `build` runs S0-S14 (signals, logger,
//! environment and command line, `RuntimeInfo`, KMS, root credentials, service shells, grids, the HTTP listener) and
//! returns an [`AppRunner`]; `AppRunner::run` runs S15-S21 (object layer, quorum, config, IAM / console / gateways,
//! background services, the internal S3 client) and then waits for the termination signal. The stage numbers are those
//! of the AppState design (spec node ad933013): the order is the Go order, it encodes real constraints (the HTTP listener
//! is up before the object layer exists; services are shells until `Init(objAPI)`).
//!
//! Every stage takes the process state explicitly ([`App`]); nothing below `main` reaches for the `app()` accessor.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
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
pub struct BootArgs<'a> {
    pub server: &'a StartArgs,
}

/// The booted server before the object layer exists (S0-S14); [`AppRunner::run`] performs S15-S21.
pub struct AppRunner {
    app: App,
    warnings: Warnings,
    handles: RootHandles,
    env_bootstrap: Option<BootstrapSpec>,
}

/// Stages S0-S14: everything up to and including the HTTP listener (the object layer does not exist yet).
pub async fn build(app: App, args: BootArgs<'_>) -> AppRunner {
    let warnings: Warnings = Arc::new(PLMutex::new(Vec::new()));
    let handles = RootHandles::default();
    start_signals(app, &handles);
    init_console_logger(app, args.server, &handles).await;
    handle_env_and_args(app, args.server).await;
    run_self_tests(app).await;
    bootstrapTrace(app, "handleKMSConfig", handleKMSConfig(app)).await;
    init_root_credentials(app).await;
    let env_bootstrap = first_start_spec(app);
    init_subsystems(app).await;
    check_tls_consistency(app);
    let getCert = app.rt.tls_certs.read().clone().map(|tlsCerts| tlsCerts.GetCertificate());
    prepare_host(app, &warnings).await;
    init_grids(app).await;
    configure_server(app, getCert).await;
    verify_system_config(app).await;
    freeze_for_sync_boot(app).await;
    AppRunner { app, warnings, handles, env_bootstrap }
}

impl AppRunner {
    /// Stages S15-S21; returns when a termination signal arrives.
    pub async fn run(self) {
        let AppRunner { app, warnings, handles, env_bootstrap } = self;
        let newObject = new_object_layer(app).await;
        set_node_names_hex(app);
        wait_for_quorum(app, &newObject).await;
        let err = init_server_config(app, &newObject, &warnings).await;
        warn_default_credentials(app, &warnings);
        spawn_iam_and_gateways(app, newObject.clone(), handles, env_bootstrap);
        spawn_background_init(app, newObject.clone(), warnings, err);
        init_server_client(app).await;
        spawn_supervised("resource metrics collection", GlobalContext.to_token(), move || async move {
            bootstrapTrace(app, "startResourceMetricsCollection", async { startResourceMetricsCollection(app).await }).await
        });
        // Add User-Agent to differentiate the requests.
        app.rt.srv_client.read().as_ref().unwrap().SetAppInfo("s3lite-perf-test", ReleaseTag);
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
    spawn_supervised("signal handler", GlobalContext.to_token(), move || handleSignals(app, handles.clone()));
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
        let s = tokio::select! {
            _ = sigint.recv() => 2,
            _ = sigterm.recv() => 15,
            _ = sigquit.recv() => 3,
        };
        let _ = app.life.os_signal_ch.0.try_send(s);
    }
}

async fn exit_on_sighup() {
    use tokio::signal::unix::{signal, SignalKind};
    let mut sighup = signal(SignalKind::hangup()).unwrap();
    // With TLS certificates loaded, certs.Manager.ReloadOnSignal(SIGHUP) takes the signal: reload, no exit.
    while sighup.recv().await.is_some() {
        if !s3lite_api::pkg::certs::sighupReloadsCerts() {
            std::process::exit(128 + 1);
        }
    }
}

/// S1: the console logger (log rotation output) and its system target.
async fn init_console_logger(app: App, ctx: &StartArgs, handles: &RootHandles) {
    bootstrapTrace(app, "newConsoleLogger", async {
        let output = initializeLogRotate(ctx);
        match &output {
            Ok(output) => {
                *logger::Output.lock() = Box::new(WriteCloserWriter(output.clone()));
                *app.tele.console_sys.write() = Some(NewConsoleLogger(&GlobalContext, Box::new(WriteCloserWriter(output.clone()))));
                handles.set_logger_output(Some(output.clone()));
            }
            Err(_) => {
                *logger::Output.lock() = Box::new(std::io::stderr());
                *app.tele.console_sys.write() = Some(NewConsoleLogger(&GlobalContext, Box::new(std::io::stderr())));
            }
        }
        let _ = logger::AddSystemTarget(&GlobalContext, app.tele.console_sys.read().clone().unwrap()).await;

        // Set node name, only set for distributed setup.
        app.tele.console_sys.read().as_ref().unwrap().SetNodeName(&app.rt);
        if let Err(err) = &output {
            // We can only log here since we need globalConsoleSys initialized
            logger::Fatal(err, "invalid --logrorate-dir option", &[]);
        }
    }).await;
}

/// S2-S4: environment files, early and regular environment variables, the command line (disk layout, endpoints, TLS)
/// and the DNS cache.
async fn handle_env_and_args(app: App, ctx: &StartArgs) {
    // Always load ENV variables from files first.
    let fileKeys = loadEnvVarsFromFiles();
    warnLegacyEnvNames(&fileKeys);
    // Handle early server environment vars
    serverHandleEarlyEnvVars(app);

    // Handle all server command args and build the disks layout
    bootstrapTrace(app, "serverHandleCmdArgs", async {
        let err = buildServerCtxt(ctx, &mut app.rt.server_ctxt.write());
        logger::FatalIf(err.as_ref().err(), "Unable to prepare the list of endpoints", &[]);

        serverHandleCmdArgs(app, app.rt.server_ctxt.read().clone());
    }).await;

    // DNS cache subsystem to reduce outgoing DNS requests
    runDNSCache(ctx);
    // Handle all server environment vars.
    serverHandleEnvVars(app).await;
}

// ---------------------------------------------------------------------------------------------------------------- S5-S9

/// S5: self-tests of the bitrot, erasure and compression implementations.
async fn run_self_tests(app: App) {
    bootstrapTrace(app, "selftests", async {
        bitrotSelfTest();
        erasureSelfTest();
        compressSelfTest().await;
    }).await;
}

/// S7: the root credentials from the environment (or generated), and the internode token derived from them.
async fn init_root_credentials(app: App) {
    bootstrapTrace(app, "rootCredentials", async {
        let mut cred = loadRootCredentials(app);
        if !cred.IsValid() && (env::Get(api::EnvAPIRootAccess, config::EnableOn) == config::EnableOff) {
            // Generate KMS based credentials if root access is disabled
            // and no ENV is set.
            cred = autoGenerateRootCredentials(app).await;
        }

        if !cred.IsValid() {
            cred = auth::DefaultCredentials();
        }

        match authenticateNode(&cred.AccessKey, &cred.SecretKey) {
            Ok(tok) => {
                *app.iam.node_auth_token.write() = tok;
            }
            Err(err) => {
                logger::Fatal(&err, "Unable to generate internode credentials", &[]);
            }
        }

        *app.iam.active_cred.write() = cred;
    }).await;
}

/// First-start bootstrap (DOS-81): validate S3LITE_DEFAULT_BUCKETS / S3LITE_DEFAULT_ACCESS_KEY / _SECRET_KEY now so a bad
/// value fails the startup, and hold S3 requests until the buckets and the key exist (released by `run`).
fn first_start_spec(app: App) -> Option<BootstrapSpec> {
    let spec = s3lite_services::first_start::server::spec_from_process_env(&app.iam.active_cred.read().AccessKey);
    if spec.is_some() {
        app.life.freezeServices();
    }
    spec
}

/// S8-S9: the help registry and the service shells (`wire`).
async fn init_subsystems(app: App) {
    bootstrapTrace(app, "initHelp", async { initHelp(&app.rt); }).await;
    bootstrapTrace(app, "initAllSubsystems", async {
        wire(app, GlobalContext.clone());
    }).await;
}

// --------------------------------------------------------------------------------------------------------------- S10-S14

/// S10: a distributed setup needs certificates exactly when its endpoints are HTTPS.
fn check_tls_consistency(app: App) {
    if !app.rt.is_dist_erasure.load(Ordering::SeqCst) {
        return;
    }
    let https = app.rt.endpoints.read().HTTPS();
    let tls = app.rt.is_tls.load(Ordering::SeqCst);
    if https && !tls {
        logger::Fatal(&Error::from(config::ErrNoCertsAndHTTPSEndpoints(None)), "Unable to start the server", &[]);
    }
    if !https && tls {
        logger::Fatal(&Error::from(config::ErrCertsAndHTTPEndpoints(None)), "Unable to start the server", &[]);
    }
}

/// S10: system resource limits and the warnings about the host (kernel, processors).
async fn prepare_host(app: App, warnings: &Warnings) {
    // Set system resources to maximum.
    bootstrapTrace(app, "setMaxResources", async {
        let _ = setMaxResources(&app.rt.server_ctxt.read());
    }).await;

    // Verify kernel release and version.
    if oldLinux() {
        warnings.lock().push(color::YellowBold("Detected a Linux kernel older than 4.0; s3.lite recommends kernel 4.x or newer to avoid known performance problems"));
    }

    // runtime.GOMAXPROCS(0) / runtime.NumCPU()
    let cpuProcs = std::thread::available_parallelism().map(std::num::NonZero::get).unwrap_or(1);
    let maxProcs = cpuProcs;
    if maxProcs < cpuProcs {
        warnings.lock().push(color::YellowBold(&format!("Detected GOMAXPROCS({maxProcs}) < NumCPU({cpuProcs}); provide all processors to s3.lite for optimal performance")));
    }
}

/// S11: the internode grid and the lock grid.
async fn init_grids(app: App) {
    bootstrapTrace(app, "initGrid", async {
        logger::FatalIf(initGlobalGrid(app, &GlobalContext, &app.rt.endpoints.read()).await.err().as_ref(), "Unable to configure server grid RPC services", &[]);
    }).await;
    bootstrapTrace(app, "initLockGrid", async {
        logger::FatalIf(initGlobalLockGrid(app, &GlobalContext, &app.rt.endpoints.read()).await.err().as_ref(), "Unable to configure server lock grid RPC services", &[]);
    }).await;
}

/// S12: the router, the grid start gates and the HTTP(S) listener.
async fn configure_server(app: App, getCert: Option<certs::GetCertificateFunc>) {
    bootstrapTrace(app, "configureServer", async {
        // The surfaces first: they register the internode handlers on the grids before the grids start.
        let (mut surfaces, management) = configureSurfaces(app, app.rt.endpoints.read().clone());
        // The management APIs share the S3 listener unless they got an address of their own.
        let adminAddr = app.rt.server_ctxt.read().AdminAddr.clone();
        let adminServer = (!adminAddr.is_empty()).then(|| Arc::new(new_admin_server(app, adminAddr, management.clone(), getCert.clone())));
        if adminServer.is_none() {
            surfaces.extend(management);
        }
        let handler = match configureServerHandlerFor(app) {
            Ok(h) => h,
            Err(err) => {
                logger::Fatal(&Error::from(config::ErrUnexpectedError(Some(&err))), "Unable to configure one of server's RPC services", &[]);
                unreachable!()
            }
        };
        // Allow grid to start after registering all services.
        app.infra.grid_start.cancel(); // close(globalGridStart)
        app.infra.lock_grid_start.cancel(); // close(globalLockGridStart)

        let httpServer = Arc::new(new_http_server(app, handler, surfaces, getCert, true));
        tokio::spawn(serve_http(app, httpServer.clone()));
        setHTTPServer(app, Some(httpServer));
        if let Some(adminServer) = adminServer {
            tokio::spawn(serve_http(app, adminServer));
        }
    }).await;
}

/// The listener of the management APIs (admin, KMS) when they have an address of their own: no S3 on it.
fn new_admin_server(app: App, addr: String, surfaces: Vec<xhttp::Surface>, getCert: Option<certs::GetCertificateFunc>) -> xhttp::Server {
    let mut server = new_http_server(app, s3lite_api::vendor::net_http::NotFoundHandler(), surfaces, getCert, false);
    server.Addrs = vec![addr];
    server
}

/// The HTTP/1 listener preserves absolute header deadlines and renews the body read/write idle limits, so transfers may
/// outlast IdleTimeout.
fn new_http_server(app: App, handler: s3lite_api::vendor::net_http::Handler, surfaces: Vec<xhttp::Surface>, getCert: Option<certs::GetCertificateFunc>, s3: bool) -> xhttp::Server {
    let mut httpServer = xhttp::NewServer(getServerListenAddrs(app));
    let idleTimeout = app.rt.server_ctxt.read().IdleTimeout;
    let readHeaderTimeout = app.rt.server_ctxt.read().ReadHeaderTimeout;
    httpServer
        .UseSurfaces(surfaces)
        .UseHandler(setCriticalErrorHandler(corsHandler(app, handler)))
        .UseTLSConfig(newTLSConfig(getCert))
        .UseIdleTimeout(idleTimeout)
        .UseReadTimeout(idleTimeout)
        .UseWriteTimeout(idleTimeout)
        .UseReadHeaderTimeout(readHeaderTimeout)
        .UseBaseContext(&GlobalContext.clone())
        .UseCustomLogger(Arc::new(|_: &str| {})) // Turn-off random logging by Go stdlib: log.New(io.Discard, "", 0)
        .UseTCPOptions(app.rt.tcp_options.read().clone());

    httpServer.TCPOptions.Trace = Some(Arc::new(move |msg: &str| bootstrapTraceMsg(app, msg)));
    if s3 {
        install_s3s_front(app, &mut httpServer);
    }
    httpServer
}

/// The S3 surface is answered by the s3s service in front of the old router; `S3LITE_S3S=on` turns it on (off until the
/// slice of the s3s adapter passes the smoke suites, then the default flips and the variable becomes the kill switch).
fn install_s3s_front(app: App, httpServer: &mut xhttp::Server) {
    if !std::env::var("S3LITE_S3S").is_ok_and(|v| v == "on") {
        return;
    }
    httpServer.UseFrontService(s3lite_s3_api::front(app));
}

/// Serves until the listener ends; a listener error is sent to the signal handler, which shuts the process down.
async fn serve_http(app: App, httpServer: Arc<xhttp::Server>) {
    let serveFn = httpServer.Init(&GlobalContext, |listenAddr: &str, err: &Error| {
        bootLogIf(&GlobalContext, Some(&anyhow!("Unable to listen on `{listenAddr}`: {err}")), &[]);
    }).await;
    let serveFn = match serveFn {
        Ok(f) => f,
        Err(err) => {
            let _ = app.life.http_server_error_ch.0.send(err);
            return;
        }
    };
    if let Err(e) = serveFn().await {
        let _ = app.life.http_server_error_ch.0.send(e);
    }
}

/// S13: in a distributed setup, validate the setup and configuration against the peers.
async fn verify_system_config(app: App) {
    if !app.rt.is_dist_erasure.load(Ordering::SeqCst) {
        return;
    }
    bootstrapTrace(app, "verifying system configuration", async {
        if let Err(err) = verifyServerSystemConfig(app, &GlobalContext, &app.rt.endpoints.read(), app.infra.grid.load_full().as_ref().unwrap()).await {
            logger::Fatal(&err, "Unable to start the server", &[]);
        }
    }).await;
}

/// S14: freeze the services until the bucket notification subsystem gets initialized (S3LITE_SYNC_BOOT).
async fn freeze_for_sync_boot(app: App) {
    if app.rt.enable_sync_boot.load(Ordering::SeqCst) {
        bootstrapTrace(app, "freezeServices", async { app.life.freezeServices(); }).await;
    }
}

// --------------------------------------------------------------------------------------------------------------- S15-S18

/// S15: the object layer over the configured endpoints (fatal on error).
async fn new_object_layer(app: App) -> Obj {
    bootstrapTrace(app, "newObjectLayer", async {
        match newObjectLayer(app, &GlobalContext, app.rt.endpoints.read().clone()).await {
            Ok(o) => o,
            Err(err) => {
                logFatalErrs(&err, &Endpoint::default(), true);
                unreachable!()
            }
        }
    }).await
}

/// S16: the hashed node names (deployment id known now).
fn set_node_names_hex(app: App) {
    for n in app.rt.nodes.read().iter() {
        let mut nodeName = n.Host.clone();
        if n.IsLocal {
            nodeName = app.rt.local_node_name.read().clone();
        }
        let nodeNameSum = Sha256::digest((nodeName + &globalDeploymentID()).as_bytes());
        app.rt.node_names_hex.write().insert(hex::encode(nodeNameSum), ());
    }
}

/// S17: wait until the object layer reports read quorum.
async fn wait_for_quorum(app: App, newObject: &Obj) {
    bootstrapTrace(app, "waitForQuorum", async {
        let mut result = newObject.Health(&Ctx::background(), HealthOptions { NoLogging: true, ..Default::default() }).await;
        while !result.HealthyRead {
            if *debugNoExit {
                logger::Info("Not waiting for quorum since we are debugging.. possible cause unhealthy sets", &[]);
                logger::Info(&result.String(), &[]);
                break;
            }
            let d = Duration::from_secs_f64(rand::random::<f64>());
            logger::Info("Waiting for quorum READ healthcheck to succeed retrying in %s.. possible cause unhealthy sets", &[&format!("{d:?}")]);
            logger::Info(&result.String(), &[]);
            tokio::time::sleep(d).await;
            result = newObject.Health(&Ctx::background(), HealthOptions { NoLogging: true, ..Default::default() }).await;
        }
    }).await;
}

/// S18: load the server configuration from the object layer; a retriable failure is returned for the startup banner.
async fn init_server_config(app: App, newObject: &Obj, warnings: &Warnings) -> Option<Error> {
    let err = bootstrapTrace(app, "initServerConfig", async {
        let mut err: Option<Error> = None;
        if let Err(e) = initServerConfig(app, GlobalContext.clone(), newObject.clone()).await {
            err = Some(config_init_failure(e));
        }
        err
    }).await;
    if !app.rt.server_ctxt.read().StrictS3Compat {
        warnings.lock().push(color::YellowBold("Strict AWS S3 compatible incoming PUT, POST content payload validation is turned off, caution is advised do not use in production"));
    }
    err
}

/// A config error that is the user's to fix ends the server; anything else is logged and carried on.
fn config_init_failure(e: Error) -> Error {
    // For any config error, we don't need to drop into safe-mode
    // instead its a user error and should be fixed by user.
    if fatalServerConfigError(&e) {
        logger::FatalIf(Some(&e), "Unable to initialize the server", &[]);
    }

    // If context was canceled
    if logger::errors_Is_msg(&e, "context canceled") {
        logger::FatalIf(Some(&e), "Server startup canceled upon user request", &[]);
    }

    bootLogIf(&GlobalContext, Some(&e), &[]);
    e
}

fn warn_default_credentials(app: App, warnings: &Warnings) {
    if app.iam.active_cred.read().Equal(&auth::DefaultCredentials()) {
        let msg = format!("Detected default credentials '{}', we recommend that you change these values with 'S3LITE_ROOT_USER' and 'S3LITE_ROOT_PASSWORD' environment variables",
            app.iam.active_cred.read());
        warnings.lock().push(color::YellowBold(&msg));
    }
}

// --------------------------------------------------------------------------------------------------------------- S19-S21

/// S19: users, credentials and policies in the background right after the config has initialized, then the console UI
/// and the FTP / SFTP gateways.
fn spawn_iam_and_gateways(app: App, newObject: Obj, handles: RootHandles, env_bootstrap: Option<BootstrapSpec>) {
    tokio::spawn(async move {
        init_iam(app, &newObject, env_bootstrap).await;
        init_console(app, &handles).await;
        start_gateways(app).await;
    });
}

async fn init_iam(app: App, newObject: &Obj, env_bootstrap: Option<BootstrapSpec>) {
    bootstrapTrace(app, "globalIAMSys.Init", async {
        let iamSys = app.iam.iam_sys.read().clone().unwrap();
        let etcdCli = app.cfg.etcd_client.read().clone();
        iamSys.Init(&GlobalContext, newObject.clone(), etcdCli, globalRefreshIAMInterval).await;
    }).await;

    // Apply the first-start bootstrap (DOS-81) once IAM is initialised, then release the held S3 requests.
    if let Some(spec) = env_bootstrap {
        bootstrapTrace(app, "envBootstrap", async {
            let iamSys = app.iam.iam_sys.read().clone().unwrap();
            let env = s3lite_services::first_start::server::BootstrapEnv::of(app);
            s3lite_services::first_start::server::run_server_bootstrap(&spec, newObject.clone(), iamSys, env).await;
        }).await;
        app.life.unfreezeServices();
    }
}

/// Initialize Console UI.
async fn init_console(app: App, handles: &RootHandles) {
    if !app.cfg.browser_enabled.load(Ordering::SeqCst) {
        return;
    }
    bootstrapTrace(app, "initConsoleServer", async {
        let srv = match initConsoleServer(app) {
            Ok(s) => s,
            Err(err) => {
                logger::FatalIf(Some(&err), "Unable to initialize console service", &[]);
                unreachable!()
            }
        };

        let srv = Arc::new(srv);
        handles.set_console(Some(srv.clone()));

        tokio::spawn(async move {
            logger::FatalIf(srv.Serve().err().as_ref(), "Unable to initialize console server", &[]);
        });
    }).await;
}

/// If we see FTP / SFTP args, start the gateways (they share one view of this server: listener facts, trace pipe, IAM).
async fn start_gateways(app: App) {
    let gw = crate::adapters::gateway_env::root_gateway_ctx(app);
    let ftp = app.rt.server_ctxt.read().FTP.clone();
    if !ftp.is_empty() {
        let gw = gw.clone();
        bootstrapTrace(app, "go startFTPServer", async {
            tokio::spawn(async move { startFTPServer(gw, ftp).await });
        }).await;
    }

    let sftp = app.rt.server_ctxt.read().SFTP.clone();
    if !sftp.is_empty() {
        bootstrapTrace(app, "go startSFTPServer", async {
            tokio::spawn(async move { startSFTPServer(gw, sftp).await });
        }).await;
    }
}

/// S20: scanner, replication, ILM, tiers, bucket metadata, site replication, batch jobs; then the startup banner.
fn spawn_background_init(app: App, newObject: Obj, warnings: Warnings, err: Option<Error>) {
    tokio::spawn(async move {
        let syncBootWarning = sync_boot_warning_timer(app, &warnings);
        init_background_services(app, &newObject).await;
        let buckets = list_buckets_for_init(app, &newObject).await;
        init_bucket_services(app, &newObject, &buckets).await;
        init_batch_jobs(app, &newObject).await;

        // Prints the formatted startup message, if err is not nil then it prints additional information as well.
        printStartupMessage(app, getAPIEndpoints(app), err);
        print_warnings(app, &newObject, &warnings);

        // deferred (reverse order): t.Stop(); bootstrapTrace(app, "unfreezeServices", unfreezeServices)
        if let Some(t) = syncBootWarning {
            t.abort();
        }
        if app.rt.enable_sync_boot.load(Ordering::SeqCst) {
            bootstrapTrace(app, "unfreezeServices", async { app.life.unfreezeServices(); }).await;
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
            color::YellowBold("- Initializing the config subsystem is taking longer than 5 minutes. Please remove 'S3LITE_SYNC_BOOT=on' to not freeze the APIs"));
    }))
}

/// Data scanner, background replication, the ILM worker pool, transition state and tier configuration.
async fn init_background_services(app: App, newObject: &Obj) {
    bootstrapTrace(app, "initDataScanner", async {
        let v = env::Get("_S3LITE_SCANNER", config::EnableOn);
        if v == config::EnableOn {
            initDataScanner(ScannerService::of(app), GlobalContext.clone(), newObject.clone());
        }
    }).await;

    bootstrapTrace(app, "initBackgroundReplication", async {
        initBackgroundReplication(app, GlobalContext.clone(), newObject.clone());
    }).await;

    bootstrapTrace(app, "initBackgroundExpiry", async {
        initBackgroundExpiry(app, GlobalContext.clone(), newObject.clone());
    }).await;

    bootstrapTrace(app, "globalTransitionState.Init", async {
        app.ilm.transition_state.read().clone().unwrap().Init(newObject.clone());
    }).await;

    spawn_tier_config_init(app, newObject.clone());
}

/// Initialize the transition tier configuration manager (in the background).
fn spawn_tier_config_init(app: App, newObject: Obj) {
    tokio::spawn(async move {
        bootstrapTrace(app, "globalTierConfigMgr.Init", async {
            let mgr = app.tiers.tier_config_mgr.read().clone().unwrap();
            if let Err(err) = mgr.Init(&GlobalContext, newObject.clone()).await {
                bootLogIf(&GlobalContext, Some(&err), &[]);
            }
        }).await;
    });
}

/// Initialize the bucket notification targets, then list the buckets for the bucket-bound services.
async fn list_buckets_for_init(app: App, newObject: &Obj) -> Vec<String> {
    bootstrapTrace(app, "initBucketTargets", async {
        let eventNotifier = app.notify.event_notifier.read().clone().unwrap();
        let r = eventNotifier.InitBucketTargets(&GlobalContext, Some(newObject.clone())).await;
        bootLogIf(&GlobalContext, r.as_ref().err(), &[]);
    }).await;

    // List buckets to initialize bucket metadata sub-sys.
    bootstrapTrace(app, "listBuckets", list_bucket_names(newObject)).await
}

/// The bucket names, retrying while the listing fails with a retriable error (an other error leaves the list empty).
async fn list_bucket_names(newObject: &Obj) -> Vec<String> {
    loop {
        let bucketsList = match newObject.ListBuckets(&GlobalContext, BucketOptions { NoMetadata: true, ..Default::default() }).await {
            Ok(b) => b,
            Err(err) => {
                if configRetriableErrors(Some(&err)) {
                    logger::Info("Waiting for list buckets to succeed to initialize buckets.. possible cause (%v)", &[&err]);
                    tokio::time::sleep(Duration::from_secs_f64(rand::random::<f64>())).await;
                    continue;
                }
                bootLogIf(&GlobalContext, Some(&err.context("Unable to list buckets to initialize bucket metadata sub-system")), &[]);
                Vec::new()
            }
        };

        return bucketsList.iter().map(|b| b.Name.clone()).collect();
    }
}

/// Bucket metadata, replication resync, site replication and the federator backend (all need the bucket list).
async fn init_bucket_services(app: App, newObject: &Obj, buckets: &[String]) {
    // Initialize bucket metadata sub-system.
    bootstrapTrace(app, "globalBucketMetadataSys.Init", async {
        let bucketMetadataSys = app.buckets.bucket_metadata_sys.read().clone().unwrap();
        let _ = bucketMetadataSys.Init(&GlobalContext, buckets.to_vec(), Some(newObject.clone())).await; // Go ignores the returned error
    }).await;

    // initialize replication resync state.
    bootstrapTrace(app, "initResync", async {
        let _ = app.repl.replication_pool.Get().await.unwrap().initResync(&GlobalContext, buckets.to_vec(), Some(newObject.clone()));
    }).await;

    // Initialize site replication manager after bucket metadata
    bootstrapTrace(app, "globalSiteReplicationSys.Init", async {
        let _ = Arc::clone(&app.repl.site_replication_sys).Init(&GlobalContext, newObject.clone()).await;
    }).await;

    // Populate existing buckets to the etcd backend
    if app.cfg.dns_config.read().is_some() {
        // Background this operation.
        bootstrapTrace(app, "go initFederatorBackend", async {
            let buckets = buckets.to_vec();
            let newObject = newObject.clone();
            tokio::spawn(async move { initFederatorBackend(app, buckets, newObject).await });
        }).await;
    }
}

/// Initialize the batch job pool and its metrics.
async fn init_batch_jobs(app: App, newObject: &Obj) {
    bootstrapTrace(app, "newBatchJobPool", async {
        app.batch.batch_job_pool.store(Some(newBatchJobPool(GlobalContext.clone(), newObject.clone(), 100, app)));
        *app.batch.batch_jobs_metrics.metrics.write() = HashMap::new(); // globalBatchJobsMetrics = batchJobMetrics{metrics: make(map[string]*batchJobInfo)}
        {
            let newObject = newObject.clone();
            tokio::spawn(async move { app.batch.batch_jobs_metrics.init(&GlobalContext, &*newObject).await });
        }
        spawn_supervised("batch job metrics purge", GlobalContext.to_token(), move || async move {
            app.batch.batch_jobs_metrics.purgeJobMetrics().await
        });
    }).await;
}

/// The warnings collected during boot, printed at the end of the startup banner so they are more noticeable.
fn print_warnings(app: App, newObject: &Obj, warnings: &Warnings) {
    if newObject.BackendInfo().StandardSCParity == 0 && !app.rt.is_erasure_sd.load(Ordering::SeqCst) {
        warnings.lock().push(color::YellowBold("The standard parity is set to 0. This can lead to data loss."));
    }

    for warn in warnings.lock().iter() {
        logger::Warning(warn, &[]);
    }
}

/// S21: the internal S3 client of the server (signed with the root credentials, over the remote-target transport).
async fn init_server_client(app: App) {
    let mut region = app.cfg.site.read().Region();
    if region == "" {
        region = "us-east-1".to_string();
    }
    bootstrapTrace(app, "globalSrvClient", async {
        let r = s3c::New(&app.rt.local_node_name.read(), s3c::Options {
            Creds: credentials::NewStaticV4(&app.iam.active_cred.read().AccessKey, &app.iam.active_cred.read().SecretKey, ""),
            Secure: app.rt.is_tls.load(Ordering::SeqCst),
            Transport: app.repl.remote_target_transport.read().clone(),
            Region: region.clone(),
            MaxRetries: s3c::NoRetries,
            ..Default::default()
        });
        logger::FatalIf(r.as_ref().err(), "Unable to initialize the internal S3 client", &[]);
        *app.rt.srv_client.write() = r.ok().map(Arc::new);
    }).await;
}

/// With the server debug log on, print the environment (credentials excluded).
fn print_debug_environment() {
    if !*serverDebugLog {
        return;
    }
    println!("== DEBUG Mode enabled ==");
    println!("Currently set environment settings:");
    let ks = vec![
        config::EnvAccessKey,
        config::EnvSecretKey,
        config::EnvRootUser,
        config::EnvRootPassword,
    ];
    for (k, v) in std::env::vars() {
        // Do not print sensitive creds in debug, under whichever spelling they are set.
        if ks.contains(&s3lite_kernel::pkg::envname::canonical(&k).as_ref()) {
            continue;
        }
        println!("{k}={v}");
    }
    println!("======");
}
