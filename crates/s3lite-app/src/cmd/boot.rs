//! The boot sequence of the server (`serverMain` of the Go port) as explicit stages. `build` runs S1-S14 (logger,
//! environment and command line, self tests, KMS, root credentials, service shells, grids, the HTTP listener) and
//! returns an [`AppRunner`]; `AppRunner::run` runs S15-S21 (object layer, quorum, config, IAM,
//! background services, the internal S3 client). The stage numbers are those
//! of the AppState design (spec node ad933013): the order is the Go order, it encodes real constraints (the HTTP listener
//! is up before the object layer exists; services are shells until `Init(objAPI)`).
//!
//! Every stage takes the process state explicitly ([`App`]); nothing below `main` reaches for a process-wide accessor. A stage
//! that cannot go on returns a [`BootError`]; the stages never end the process.
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::cmd::{App, boot, cli, run, wire};
use crate::cmd::boot_error::{BootError, BootResult, OrBootError};
use crate::cmd::cli::StartArgs;
use crate::cmd::common_main::{
    auto_generate_root_credentials, build_server_ctxt, handle_kms_config, load_env_vars_from_files,
    load_root_credentials, run_dns_cache, server_handle_early_env_vars, server_handle_env_vars,
    warn_legacy_env_names,
};
use crate::cmd::process_handles::RootHandles;
use crate::cmd::server_main::{
    WriteCloserWriter, create_object_layer, fatal_server_config_error, get_server_listen_addrs,
    initialize_log_rotate, initialize_server_config, server_handle_cmd_args,
};
use crate::cmd::server_rlimit::set_max_resources;
use crate::cmd::server_startup_msg::print_startup_message;
use crate::cmd::signals::sd_notify;
use s3lite_api::cmd::{
    configure_surfaces, console_surface, grid, init_federator_backend, is_console_dir,
    verify_server_system_config,
};
use s3lite_api::cmd::grid::{init_global_grid, init_global_lock_grid};
use s3lite_config::internal::config::drive;
use s3lite_erasure::cmd::{SelfTestError, bitrot_self_test, erasure_self_test};
use s3lite_erasure::support::boot_log_if;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::hubs::iam::{IamLifecycle, tls};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_services::cmd::{
    AuthPorts, BATCH_METRICS_PURGE_INTERVAL, BatchMetricsView, BatchSlots, BucketEncryptionQueries,
    BucketMetadataRefresh, BucketMetadataRegistry, BucketMetadataStore, BucketObjectLockQueries,
    BucketPolicyQueries, BucketQuotaQueries, BucketVersioningQueries, ConfigStoreAccess,
    DataUsageCacheIO, GLOBAL_REFRESH_IAM_INTERVAL, IamStoreSlots, IlmSlots, LifecycleSysHandle,
    NotificationRules, NotificationTargets, Probe, RELEASE_TAG,
    RESOURCE_METRICS_COLLECTION_INTERVAL, RemoteTargetAdministration, ReplicationResync,
    ReplicationStatsReports, ScannerService, ServerOptions, SiteReplicationDiagnostics,
    SiteReplicationStartup, SrDepsPorts, TierConfigReloading, Type, authenticate_node,
    bootstrap_trace, bootstrap_trace_msg, bucket_metadata_sys, buckets, cfg,
    collect_resource_metrics_every, compress_self_test, config_retriable_errors, event_notifier,
    get_api_endpoints, iam_sys, init_background_expiry, init_background_replication,
    init_data_scanner, init_help, new_batch_job_pool, new_console_logger, new_tls_config, probe,
    region, replication_pool, service, set_http_server,
};
use s3lite_types::cmd::{HTTPRangeSpecMethods, create_server_endpoints};
use s3lite_types::cmd::bucket_options::BucketOptions;
use s3lite_types::prelude::{Error, Result};
use s3lite_types::reloc::erasure::{HealthOptions, HealthResult};
use s3lite_xl_storage::host::XlStorageHost;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::sse::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_services::cmd::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use std::io::Write as _;
use parking_lot::Mutex as PLMutex;
use s3lite_api::internal::auth;
use s3lite_api::internal::color;
use s3lite_api::internal::config;
use s3lite_api::internal::config::api;
use s3lite_api::internal::http as xhttp;
use s3lite_api::internal::logger;
use s3lite_api::pkg::certs;
use s3lite_api::pkg::env;
use s3lite_api::s3_client as s3c;
use s3lite_api::s3_client::pkg::credentials;
use s3lite_ctx::Ctx;
use s3lite_rt::supervisor::spawn_supervised;
use s3lite_services::first_start::spec::BootstrapSpec;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::sync::atomic::Ordering;

type Obj = Arc<dyn ObjectLayer>;

/// The warnings collected during boot, printed at the end of the startup so they are more noticeable. Clones share the list.
#[derive(Clone, Default)]
pub(crate) struct BootWarnings(Arc<PLMutex<Vec<String>>>);

impl BootWarnings {
    pub(crate) fn push(&self, warning: &str) {
        self.0.lock().push(color::yellow_bold(warning));
    }

    pub(crate) fn print(&self) {
        for warning in self.0.lock().iter() {
            logger::warning(warning, &[]);
        }
    }

    #[cfg(test)]
    pub(crate) fn texts(&self) -> Vec<String> {
        self.0.lock().clone()
    }
}

/// The booted server before the object layer exists (S1-S14); [`AppRunner::run`] performs S15-S21.
pub(crate) struct AppRunner {
    app: App,
    warnings: BootWarnings,
    env_bootstrap: Option<BootstrapSpec>,
}

/// The service shell `slot` holds. The shells are created by `wire` (S9) before any stage that reads them runs, so an empty
/// slot is a bug of the boot order and stops the boot with the name of the service.
pub(crate) fn wired<T>(slot: Option<T>, name: &str) -> T {
    match slot {
        Some(service) => service,
        None => panic!("the service {name} is not wired: a boot stage runs before wire"),
    }
}

/// A stage of the boot that has not started: the future is lazy, nothing runs before it is awaited.
type Stage<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = BootResult<()>> + 'a>>;

/// Runs the stages one after the other; the first that fails ends the boot and the stages after it never start.
async fn in_order(stages: Vec<Stage<'_>>) -> BootResult<()> {
    for stage in stages {
        stage.await?;
    }
    Ok(())
}

/// Stages S1-S14: everything up to and including the HTTP listener (the object layer does not exist yet).
pub(crate) async fn build(app: App, server: &StartArgs, handles: &RootHandles) -> BootResult<AppRunner> {
    let env_bootstrap = RefCell::new(None);
    in_order(vec![Box::pin(boot_configuration(app, server, handles, &env_bootstrap)), Box::pin(boot_listener(app))]).await?;
    Ok(AppRunner { app, warnings: BootWarnings::default(), env_bootstrap: env_bootstrap.into_inner() })
}

/// Stages S1-S7: the logger, the environment and arguments, the self tests, the KMS and the root credentials; the
/// bootstrap spec the environment asks for on the first start goes to `env_bootstrap`.
async fn boot_configuration(app: App, server: &StartArgs, handles: &RootHandles, env_bootstrap: &RefCell<Option<BootstrapSpec>>) -> BootResult<()> {
    in_order(vec![
        Box::pin(init_console_logger(app, server, handles)),
        Box::pin(handle_env_and_args(app, server)),
        Box::pin(run_self_tests(app)),
        Box::pin(bootstrap_trace(app, "handleKMSConfig", handle_kms_config(app))),
        Box::pin(init_root_credentials(app)),
        Box::pin(async {
            *env_bootstrap.borrow_mut() = first_start_spec(app)?;
            Ok(())
        }),
    ])
    .await
}

/// Stages S8-S14: the subsystems, the host, the grids and the HTTP listener.
async fn boot_listener(app: App) -> BootResult<()> {
    in_order(vec![
        Box::pin(init_subsystems(app)),
        Box::pin(async { check_tls_consistency(app) }),
        Box::pin(prepare_host(app)),
        Box::pin(init_grids(app)),
        Box::pin(configure_server(app)),
        Box::pin(verify_system_config(app)),
    ])
    .await
}

/// What the stages after the object layer share.
struct ObjectBoot {
    app: App,
    warnings: BootWarnings,
    env_bootstrap: RefCell<Option<BootstrapSpec>>,
    object: RefCell<Option<Obj>>,
    config_error: RefCell<Option<Error>>,
}

impl ObjectBoot {
    /// The object layer of the server; the stages that need it run after the stage that creates it.
    fn object(&self) -> Obj {
        match self.object.borrow().clone() {
            Some(object) => object,
            None => panic!("a boot stage needs the object layer before the stage that creates it has run"),
        }
    }

    /// S15-S16: the object layer, the hashed node names.
    async fn create_object_layer(&self) -> BootResult<()> {
        let created = new_object_layer(self.app).await?;
        *self.object.borrow_mut() = Some(created);
        set_node_names_hex(self.app);
        Ok(())
    }

    /// S17-S18: the read quorum, the server configuration (a retriable failure is kept for the startup message).
    async fn load_configuration(&self) -> BootResult<()> {
        wait_for_quorum(self.app, &self.object()).await;
        init_server_config(self.app, &self.object()).await.map(|error| *self.config_error.borrow_mut() = error)
    }

    /// S19-S20: users and policies, and the background services, in the background.
    async fn start_background_services(&self) -> BootResult<()> {
        warn_default_credentials(self.app, &self.warnings);
        spawn_iam(self.app, self.object(), self.env_bootstrap.take());
        spawn_background_init(self.app, self.object(), self.warnings.clone(), self.config_error.take());
        Ok(())
    }

    /// The metrics of the resources and the readiness message to systemd.
    async fn start_metrics(&self) -> BootResult<()> {
        let app = self.app;
        spawn_supervised("resource metrics collection", GLOBAL_CONTEXT.to_token(), move || async move {
            bootstrap_trace(app, "startResourceMetricsCollection", async { collect_resource_metrics_every(app, &GLOBAL_CONTEXT, RESOURCE_METRICS_COLLECTION_INTERVAL).await }).await
        });
        let _ = sd_notify::notify(&[sd_notify::NotifyState::Ready]);
        Ok(())
    }
}

impl AppRunner {
    /// Stages S15-S21; returns when the services are initialising in the background.
    pub(crate) async fn run(self) -> BootResult<()> {
        let boot = ObjectBoot {
            app: self.app,
            warnings: self.warnings,
            env_bootstrap: RefCell::new(self.env_bootstrap),
            object: RefCell::new(None),
            config_error: RefCell::new(None),
        };
        in_order(vec![
            Box::pin(boot.create_object_layer()),
            Box::pin(boot.load_configuration()),
            Box::pin(init_server_client(boot.app)),
            Box::pin(boot.start_background_services()),
            Box::pin(boot.start_metrics()),
        ])
        .await
    }
}



/// S1: the console logger (log rotation output) and its system target.
async fn init_console_logger(app: App, ctx: &StartArgs, handles: &RootHandles) -> BootResult<()> {
    bootstrap_trace(app, "newConsoleLogger", async {
        let output = initialize_log_rotate(ctx).or_boot_error("invalid --log-dir option")?;
        *logger::OUTPUT.lock() = Box::new(WriteCloserWriter(output.clone()));
        let console_sys = new_console_logger(&GLOBAL_CONTEXT, Box::new(WriteCloserWriter(output.clone())));
        *app.tele.console_sys.write() = Some(console_sys.clone());
        handles.set_logger_output(output);
        let _ = logger::add_system_target(&GLOBAL_CONTEXT, console_sys.clone()).await;

        // Set node name, only set for distributed setup.
        console_sys.set_node_name(app.host_ports().node.is_dist_erasure(), &app.host_ports().node.local_node_name()).or_boot_error("Unable to start console logging subsystem")?;
        Ok(())
    }).await
}

/// S2-S4: environment files, early and regular environment variables, the command line (disk layout, endpoints, TLS)
/// and the DNS cache.
async fn handle_env_and_args(app: App, ctx: &StartArgs) -> BootResult<()> {
    in_order(vec![
        // Always load ENV variables from files first.
        Box::pin(async { load_env_vars_from_files().map(|file_keys| warn_legacy_env_names(&file_keys)) }),
        // Handle early server environment vars
        Box::pin(async { server_handle_early_env_vars(app) }),
        // Handle all server command args and build the disks layout
        Box::pin(bootstrap_trace(app, "serverHandleCmdArgs", async { handle_command_line(app, ctx) })),
        // DNS cache subsystem to reduce outgoing DNS requests
        Box::pin(async {
            run_dns_cache(ctx);
            Ok(())
        }),
        // Handle all server environment vars.
        Box::pin(server_handle_env_vars(app)),
    ])
    .await
}

/// The command line: the server context (the disk layout among others), then the endpoints, the TLS and the node it makes.
fn handle_command_line(app: App, ctx: &StartArgs) -> BootResult<()> {
    let built = build_server_ctxt(ctx, &mut app.cells.rt.server_ctxt.write());
    built.and_then(|()| server_handle_cmd_args(app, app.cells.rt.server_ctxt.read().clone()))
}



/// S5: self-tests of the bitrot, erasure and compression implementations.
async fn run_self_tests(app: App) -> BootResult<()> {
    bootstrap_trace(app, "selftests", async {
        first_failed_self_test([bitrot_self_test(), erasure_self_test(), compress_self_test().await])
    }).await
}

/// The first self test that failed stops the boot.
fn first_failed_self_test(outcomes: impl IntoIterator<Item = Result<()>>) -> BootResult<()> {
    outcomes.into_iter().try_for_each(|outcome| outcome.map_err(|error| BootError::fatal(error.to_string(), SelfTestError::Failure)))
}

/// S7: the root credentials from the environment (or generated), and the internode token derived from them.
async fn init_root_credentials(app: App) -> BootResult<()> {
    bootstrap_trace(app, "rootCredentials", async {
        let mut credentials = load_root_credentials(app)?;
        if !credentials.is_valid() && (env::get_value(api::ENV_API_ROOT_ACCESS, config::ENABLE_ON) == config::ENABLE_OFF) {
            // Generate KMS based credentials if root access is disabled
            // and no ENV is set.
            credentials = auto_generate_root_credentials(app).await?;
        }

        if !credentials.is_valid() {
            credentials = auth::default_credentials();
        }

        authenticate_node(&credentials.access_key, &credentials.secret_key).or_boot_error("Unable to generate internode credentials").map(|token| {
            *app.iam.node_auth_token.write() = token;
            *app.iam.active_cred.write() = credentials;
        })
    }).await
}

/// First-start bootstrap (DOS-81): validate S3LITE_DEFAULT_BUCKETS / S3LITE_DEFAULT_ACCESS_KEY / _SECRET_KEY now so a bad
/// value fails the startup, and hold S3 requests until the buckets and the key exist (released by `run`).
fn first_start_spec(app: App) -> BootResult<Option<BootstrapSpec>> {
    let spec = s3lite_services::first_start::server::spec_from_process_env(&app.iam.active_cred.read().access_key).or_boot_error(FIRST_START_MESSAGE)?;
    if spec.is_some() {
        app.life.freeze_services();
    }
    Ok(spec)
}

/// What the operator is told when the first-start bootstrap is invalid or fails.
const FIRST_START_MESSAGE: &str = "Invalid first-start bootstrap configuration";

/// S8-S9: the help registry and the service shells (`wire`).
async fn init_subsystems(app: App) -> BootResult<()> {
    bootstrap_trace(app, "initHelp", async { init_help(app.host_ports()); }).await;
    bootstrap_trace(app, "initAllSubsystems", async {
        wire(app, GLOBAL_CONTEXT.clone());
    }).await;
    Ok(())
}

// --------------------------------------------------------------------------------------------------------------- S10-S14

/// S10: a distributed setup needs certificates exactly when its endpoints are HTTPS.
fn check_tls_consistency(app: App) -> BootResult<()> {
    if !app.cells.rt.is_dist_erasure.load(Ordering::SeqCst) {
        return Ok(());
    }
    let https = app.cells.rt.endpoints.read().https();
    let tls = app.cells.rt.is_tls.load(Ordering::SeqCst);
    match (https, tls) {
        (true, false) => Err(BootError::fatal("Unable to start the server", config::err_no_certs_and_https_endpoints(None))),
        (false, true) => Err(BootError::fatal("Unable to start the server", config::err_certs_and_http_endpoints(None))),
        _ => Ok(()),
    }
}

/// S10: system resource limits.
async fn prepare_host(app: App) -> BootResult<()> {
    // Set system resources to maximum.
    bootstrap_trace(app, "setMaxResources", async {
        let _ = set_max_resources();
        Ok(())
    }).await
}

/// S11: the internode grid and the lock grid.
async fn init_grids(app: App) -> BootResult<()> {
    bootstrap_trace(app, "initGrid", async {
        init_global_grid(app, &GLOBAL_CONTEXT, &app.cells.rt.endpoints.read()).await.or_boot_error("Unable to configure server grid RPC services")
    }).await?;
    bootstrap_trace(app, "initLockGrid", async {
        init_global_lock_grid(app, &GLOBAL_CONTEXT, &app.cells.rt.endpoints.read()).await.or_boot_error("Unable to configure server lock grid RPC services")
    }).await
}

/// The directory the web console is looked for in when no directory is given.
const DEFAULT_CONSOLE_DIR: &str = "frontend/dist";

/// The surface of the web console: the directory given with `--console-dir`, or `frontend/dist` when that holds a console
/// (a directory with an `index.html`). A directory that was given and holds none is a mistake worth a warning; without one
/// the console is simply not served.
fn console_surface_for(console_dir: &str) -> Option<xhttp::Surface> {
    let given = !console_dir.is_empty();
    let dir = std::path::PathBuf::from(if given { console_dir } else { DEFAULT_CONSOLE_DIR });
    if !is_console_dir(&dir) {
        if given {
            logger::warning("the console directory `%s` has no index.html: the web console is not served", &[&dir.display()]);
        }
        return None;
    }
    logger::info("serving the web console from `%s` at /_console/", &[&dir.display()]);
    Some(console_surface(dir))
}

/// S12: the router, the grid start gates and the HTTP(S) listener.
async fn configure_server(app: App) -> BootResult<()> {
    bootstrap_trace(app, "configureServer", async {
        let get_cert: Option<certs::GetCertificateFunc> = app.cells.rt.tls_certs.read().clone().map(|tls_certs| tls_certs.get_certificate());
        // The surfaces first: they register the internode handlers on the grids before the grids start.
        let (mut surfaces, mut management) = configure_surfaces(app, app.cells.rt.endpoints.read().clone());
        management.extend(console_surface_for(&app.cells.rt.server_ctxt.read().console_dir));
        // The management APIs share the S3 listener unless they got an address of their own.
        let admin_addr = app.cells.rt.server_ctxt.read().admin_addr.clone();
        let admin_server = (!admin_addr.is_empty()).then(|| Arc::new(new_admin_server(app, admin_addr, management.clone(), get_cert.clone())));
        if admin_server.is_none() {
            surfaces.extend(management);
        }
        // Allow grid to start after registering all services.
        app.infra.grid_start.cancel(); // close(globalGridStart)
        app.infra.lock_grid_start.cancel(); // close(globalLockGridStart)

        let http_server = Arc::new(new_http_server(app, surfaces, get_cert, true));
        tokio::spawn(serve_http(app, http_server.clone()));
        set_http_server(&app.infra, &app.life, Some(http_server));
        if let Some(admin_server) = admin_server {
            tokio::spawn(serve_http(app, admin_server));
        }
        Ok(())
    }).await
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
    let idle_timeout = app.cells.rt.server_ctxt.read().idle_timeout;
    let read_header_timeout = app.cells.rt.server_ctxt.read().read_header_timeout;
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
        .use_tcp_options(app.cells.rt.tcp_options.read().clone());

    http_server.tcp_options.trace = Some(Arc::new(move |message: &str| bootstrap_trace_msg(app, message)));
    if s3 {
        http_server.use_front_service(s3lite_s3_api::front(app));
    }
    http_server
}

/// Serves until the listener ends; a listener error is sent to the signal handler, which shuts the process down.
async fn serve_http(app: App, http_server: Arc<xhttp::Server>) {
    let started = http_server.initialize(&GLOBAL_CONTEXT, |listen_addr: &str, err: &Error| {
        boot_log_if(&GLOBAL_CONTEXT, Some(&anyhow!("Unable to listen on `{listen_addr}`: {err}")), &[]);
    }).await;
    let ended = match started {
        Ok(serve_fn) => serve_fn().await,
        Err(error) => Err(error),
    };
    if let Err(error) = ended {
        let _ = app.life.http_server_error_ch.0.send(error);
    }
}

/// S13: in a distributed setup, validate the setup and configuration against the peers.
async fn verify_system_config(app: App) -> BootResult<()> {
    if !app.cells.rt.is_dist_erasure.load(Ordering::SeqCst) {
        return Ok(());
    }
    bootstrap_trace(app, "verifying system configuration", async {
        let grid = app.infra.grid.load_full().unwrap_or_else(|| panic!("the grid is not initialized: verify_system_config runs after init_grids"));
        verify_server_system_config(app, &GLOBAL_CONTEXT, &app.cells.rt.endpoints.read(), &grid).await.or_boot_error("Unable to start the server")
    }).await
}

// --------------------------------------------------------------------------------------------------------------- S15-S18

/// S15: the object layer over the configured endpoints (fatal on error).
async fn new_object_layer(app: App) -> BootResult<Obj> {
    bootstrap_trace(app, "newObjectLayer", async {
        create_object_layer(app, &GLOBAL_CONTEXT, app.cells.rt.endpoints.read().clone()).await.or_boot_error("Unable to initialize the object layer")
    }).await
}

/// S16: the hashed node names (deployment id known now).
fn set_node_names_hex(app: App) {
    for n in app.cells.rt.nodes.read().iter() {
        let mut node_name = n.host.clone();
        if n.is_local {
            node_name = app.cells.rt.local_node_name.read().clone();
        }
        let node_name_sum = Sha256::digest((node_name + &app.cells.rt.deployment_id()).as_bytes());
        app.cells.rt.node_names_hex.write().insert(hex::encode(node_name_sum), ());
    }
}

/// S17: wait until the object layer reports read quorum.
async fn wait_for_quorum(app: App, new_object: &Obj) {
    let probe = || async { new_object.health(&Ctx::background(), HealthOptions { no_logging: true, ..Default::default() }).await };
    bootstrap_trace(app, "waitForQuorum", until_read_healthy(probe)).await;
}

/// Probes the object layer until it reports read quorum, with a random pause of less than a second between the probes.
async fn until_read_healthy<Probe, Outcome>(mut probe: Probe)
where
    Probe: FnMut() -> Outcome,
    Outcome: std::future::Future<Output = HealthResult>,
{
    loop {
        let result = probe().await;
        if result.healthy_read {
            return;
        }
        let duration = Duration::from_secs_f64(rand::random::<f64>());
        logger::info("Waiting for quorum READ healthcheck to succeed retrying in %s.. possible cause unhealthy sets", &[&format!("{duration:?}")]);
        logger::info(&result.string(), &[]);
        tokio::time::sleep(duration).await;
    }
}

/// S18: load the server configuration from the object layer; a retriable failure is returned for the startup message.
async fn init_server_config(app: App, new_object: &Obj) -> BootResult<Option<Error>> {
    let error = bootstrap_trace(app, "initServerConfig", async {
        initialize_server_config(app, GLOBAL_CONTEXT.clone(), new_object.clone()).await.err()
    }).await;
    error.map(config_init_failure).transpose()
}

/// A config error that is the user's to fix ends the server; anything else is logged and carried on.
fn config_init_failure(error: Error) -> BootResult<Error> {
    // For any config error, we don't need to drop into safe-mode
    // instead its a user error and should be fixed by user.
    if fatal_server_config_error(&error) {
        return Err(BootError::fatal("Unable to initialize the server", error));
    }

    // If context was canceled
    if logger::errors_is_msg(&error, "context canceled") {
        return Err(BootError::fatal("Server startup canceled upon user request", error));
    }

    boot_log_if(&GLOBAL_CONTEXT, Some(&error), &[]);
    Ok(error)
}

fn warn_default_credentials(app: App, warnings: &BootWarnings) {
    if app.iam.active_cred.read().equal(&auth::default_credentials()) {
        warnings.push(&format!("Detected default credentials '{}', we recommend that you change these values with 'S3LITE_ROOT_USER' and 'S3LITE_ROOT_PASSWORD' environment variables",
            app.iam.active_cred.read()));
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
        let iam_sys = wired(app.iam.iam_sys.as_ref(), "IAM");
        let etcd_cli = app.cells.cfg.etcd_client.read().clone();
        iam_sys.initialize(&GLOBAL_CONTEXT, new_object.clone(), etcd_cli, GLOBAL_REFRESH_IAM_INTERVAL).await;
    }).await;

    // Apply the first-start bootstrap (DOS-81) once IAM is initialised, then release the held S3 requests.
    if let Some(spec) = env_bootstrap {
        bootstrap_trace(app, "envBootstrap", async {
            let iam_sys = wired(app.iam.iam_sys.as_ref(), "IAM");
            let env = s3lite_services::first_start::server::BootstrapEnv::of(app);
            if let Err(error) = s3lite_services::first_start::server::run_server_bootstrap(&spec, new_object.clone(), iam_sys, env).await {
                BootError::fatal(FIRST_START_MESSAGE, error).report();
            }
        }).await;
        app.life.unfreeze_services();
    }
}

/// S20: scanner, replication, ILM, tiers, bucket metadata, site replication, batch jobs; then the startup banner.
fn spawn_background_init(app: App, new_object: Obj, warnings: BootWarnings, err: Option<Error>) {
    tokio::spawn(async move {
        init_background_services(app, &new_object).await;
        let buckets = list_buckets_for_init(app, &new_object).await;
        init_bucket_services(app, &new_object, &buckets).await;
        init_batch_jobs(app, &new_object).await;

        // Prints the formatted startup message, if err is not nil then it prints additional information as well.
        print_startup_message(app, get_api_endpoints(app.host_ports()), err);
        warn_standard_parity(app, new_object.backend_info().standard_sc_parity, &warnings);
        warnings.print();
    });
}

/// Data scanner, background replication, the ILM worker pool, transition state and tier configuration.
async fn init_background_services(app: App, new_object: &Obj) {
    bootstrap_trace(app, "initDataScanner", async {
        init_data_scanner(ScannerService::of(app), GLOBAL_CONTEXT.clone(), new_object.clone());
    }).await;

    bootstrap_trace(app, "initBackgroundReplication", async {
        init_background_replication(app, GLOBAL_CONTEXT.clone(), new_object.clone());
    }).await;

    bootstrap_trace(app, "initBackgroundExpiry", async {
        init_background_expiry(app, GLOBAL_CONTEXT.clone(), new_object.clone());
    }).await;

    bootstrap_trace(app, "globalTransitionState.Init", async {
        wired(app.ilm.transition_state_now(), "transition state").initialize(new_object.clone());
    }).await;

    spawn_tier_config_init(app, new_object.clone());
}

/// Initialize the transition tier configuration manager (in the background).
fn spawn_tier_config_init(app: App, new_object: Obj) {
    tokio::spawn(async move {
        bootstrap_trace(app, "globalTierConfigMgr.Init", async {
            let mgr = wired(app.tiers.tier_config_mgr.as_ref(), "tier configuration");
            boot_log_if(&GLOBAL_CONTEXT, mgr.initialize(&GLOBAL_CONTEXT, new_object.clone()).await.as_ref().err(), &[]);
        }).await;
    });
}

/// Initialize the bucket notification targets, then list the buckets for the bucket-bound services.
async fn list_buckets_for_init(app: App, new_object: &Obj) -> Vec<String> {
    bootstrap_trace(app, "initBucketTargets", async {
        let event_notifier = wired(app.notify.event_notifier.as_ref(), "event notifier");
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
        let bucket_metadata_sys = wired(app.buckets.bucket_metadata_sys.as_ref(), "bucket metadata");
        let _ = bucket_metadata_sys.initialize(&GLOBAL_CONTEXT, buckets.to_vec(), Some(new_object.clone())).await; // Go ignores the returned error
    }).await;

    // initialize replication resync state.
    bootstrap_trace(app, "initResync", async {
        let _ = app.repl.replication_pool.get_value().await.map(|replication_pool| replication_pool.init_resync(&GLOBAL_CONTEXT, buckets.to_vec(), Some(new_object.clone())));
    }).await;

    // Initialize site replication manager after bucket metadata
    bootstrap_trace(app, "globalSiteReplicationSys.Init", async {
        if let Some(system) = app.repl.site_replication_sys.clone() {
            let _ = system.initialize(&GLOBAL_CONTEXT, new_object.clone()).await;
        }
    }).await;

    // Populate existing buckets to the etcd backend
    if app.cells.cfg.dns_config.read().is_some() {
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
        app.batch.set_batch_pool(Some(new_batch_job_pool(GLOBAL_CONTEXT.clone(), new_object.clone(), 100, app)));
        *app.batch.job_metrics().metrics.write() = HashMap::new(); // globalBatchJobsMetrics = batchJobMetrics{metrics: make(map[string]*batchJobInfo)}
        {
            let new_object = new_object.clone();
            tokio::spawn(async move { app.batch.job_metrics().init(&GLOBAL_CONTEXT, &*new_object).await });
        }
        spawn_supervised("batch job metrics purge", GLOBAL_CONTEXT.to_token(), move || async move {
            app.batch.job_metrics().purge_job_metrics(&GLOBAL_CONTEXT, &app.infra, BATCH_METRICS_PURGE_INTERVAL).await
        });
    }).await;
}

/// A standard parity of 0 outside of a single-drive setup loses data on the first failed drive.
fn warn_standard_parity(app: App, standard_parity: i32, warnings: &BootWarnings) {
    if standard_parity == 0 && !app.cells.rt.is_erasure_sd.load(Ordering::SeqCst) {
        warnings.push("The standard parity is set to 0. This can lead to data loss.");
    }
}

/// S21: the internal S3 client of the server (signed with the root credentials, over the remote-target transport).
async fn init_server_client(app: App) -> BootResult<()> {
    let site_region = app.cells.cfg.site.read().region();
    let region = if site_region.is_empty() { "us-east-1".to_string() } else { site_region };
    bootstrap_trace(app, "globalSrvClient", async {
        let client = s3c::new(&app.cells.rt.local_node_name.read(), s3c::Options {
            creds: credentials::new_static_v4(&app.iam.active_cred.read().access_key, &app.iam.active_cred.read().secret_key, ""),
            secure: app.cells.rt.is_tls.load(Ordering::SeqCst),
            transport: app.repl.remote_target_transport.read().clone(),
            region,
            max_retries: s3c::NO_RETRIES,
            ..Default::default()
        }).or_boot_error("Unable to initialize the internal S3 client")?;
        // Add User-Agent to differentiate the requests.
        client.set_app_info("s3lite-perf-test", RELEASE_TAG);
        *app.cells.rt.srv_client.write() = Some(Arc::new(client));
        Ok(())
    }).await
}

#[cfg(test)]
mod tests;
