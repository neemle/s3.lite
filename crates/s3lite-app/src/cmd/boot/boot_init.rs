use crate::cmd::*;
use s3lite_api::prelude::*;
use s3lite_api::internal::http as xhttp;
use s3lite_api::internal::{auth, config, logger};
use s3lite_api::internal::config::api;
use s3lite_api::pkg::{certs, env};
use s3lite_services::first_start::spec::BootstrapSpec;
use std::cell::RefCell;
use std::sync::atomic::Ordering;
use crate::cmd::boot::BootWarnings;
use crate::cmd::boot::AppRunner;
use crate::cmd::boot::config_init::{new_http_server, serve_http, verify_system_config};
use crate::cmd::boot::stage::Stage;
use crate::cmd::boot::constants::{DEFAULT_CONSOLE_DIR, FIRST_START_MESSAGE};

/// The service shell `slot` holds. The shells are created by `wire` (S9) before any stage that reads them runs, so an empty
/// slot is a bug of the boot order and stops the boot with the name of the service.
pub(crate) fn wired<T>(slot: Option<T>, name: &str) -> T {
    match slot {
        Some(service) => service,
        None => panic!("the service {name} is not wired: a boot stage runs before wire"),
    }
}

/// Runs the stages one after the other; the first that fails ends the boot and the stages after it never start.
pub(super) async fn in_order(stages: Vec<Stage<'_>>) -> BootResult<()> {
    for stage in stages {
        stage.await?;
    }
    Ok(())
}

/// Stages S1-S14: everything up to and including the HTTP listener (the object layer does not exist yet).
pub(crate) async fn build(app: App, server: &StartArgs, handles: &RootHandles) -> BootResult<AppRunner> {
    build_with_listener(app, server, handles, &xhttp::TcpListenerFactory).await
}

pub(super) async fn build_with_listener(
    app: App,
    server: &StartArgs,
    handles: &RootHandles,
    factory: &'static dyn xhttp::ListenerFactory,
) -> BootResult<AppRunner> {
    let env_bootstrap = RefCell::new(None);
    in_order(vec![Box::pin(boot_configuration(app, server, handles, &env_bootstrap)), Box::pin(boot_listener(app, factory))]).await?;
    Ok(AppRunner { app, warnings: BootWarnings::default(), env_bootstrap: env_bootstrap.into_inner() })
}

/// Stages S1-S7: the logger, the environment and arguments, the self tests, the KMS and the root credentials; the
/// bootstrap spec the environment asks for on the first start goes to `env_bootstrap`.
pub(super) async fn boot_configuration(app: App, server: &StartArgs, handles: &RootHandles, env_bootstrap: &RefCell<Option<BootstrapSpec>>) -> BootResult<()> {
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
async fn boot_listener(app: App, factory: &'static dyn xhttp::ListenerFactory) -> BootResult<()> {
    in_order(vec![
        Box::pin(init_subsystems(app)),
        Box::pin(async { check_tls_consistency(app) }),
        Box::pin(prepare_host(app)),
        Box::pin(init_grids(app)),
        Box::pin(configure_server(app, factory)),
        Box::pin(verify_system_config(app)),
    ])
    .await
}

/// S1: the console logger (log rotation output) and its system target.
async fn init_console_logger(app: App, ctx: &StartArgs, handles: &RootHandles) -> BootResult<()> {
    bootstrap_trace(app, "newConsoleLogger", async {
        let output = initialize_log_rotate(ctx).or_boot_error("invalid --log-dir option")?;
        *logger::OUTPUT.lock() = Box::new(WriteCloserWriter(output.clone()));
        // The console logger starts before the drive layout determines a local node name.
        let console_sys = new_console_logger(&GLOBAL_CONTEXT, Box::new(WriteCloserWriter(output.clone())));
        *app.tele.console_sys.write() = Some(console_sys.clone());
        handles.set_logger_output(output);
        let _ = logger::add_system_target(&GLOBAL_CONTEXT, console_sys).await;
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

/// The command line: the server context (the disk layout among others), then the endpoints, the TLS and the node it makes, and
/// the system directory of the drives the endpoints name.
fn handle_command_line(app: App, ctx: &StartArgs) -> BootResult<()> {
    let built = build_server_ctxt(ctx, &mut app.cells.rt.server_ctxt.write());
    built.and_then(|()| server_handle_cmd_args(app, app.cells.rt.server_ctxt.read().clone())).and_then(|()| init_sys_dirs(app))
}

/// S5: self-tests of the bitrot, erasure and compression implementations.
async fn run_self_tests(app: App) -> BootResult<()> {
    bootstrap_trace(app, "selftests", async {
        first_failed_self_test([bitrot_self_test(), erasure_self_test(), compress_self_test().await])
    }).await
}

/// The first self test that failed stops the boot.
pub(super) fn first_failed_self_test(outcomes: impl IntoIterator<Item = Result<()>>) -> BootResult<()> {
    outcomes.into_iter().try_for_each(|outcome| outcome.map_err(|error| BootError::fatal(error.to_string(), SelfTestError::Failure)))
}

/// S7: the root credentials from the environment (or generated), and the internode token derived from them.
pub(super) async fn init_root_credentials(app: App) -> BootResult<()> {
    init_root_credentials_of(app, s3lite_kernel::domain::kernel::vendor::active()).await
}

/// [`init_root_credentials`] for the profile of a vendor: when no supported source gives a valid credential, the built-in one
/// is not taken while the vendor's own root settings are set (see `refuse_retired_root_settings`).
pub(super) async fn init_root_credentials_of(app: App, vendor: &s3lite_kernel::domain::kernel::vendor::Vendor) -> BootResult<()> {
    bootstrap_trace(app, "rootCredentials", async {
        let mut credentials = load_root_credentials(app)?;
        if !credentials.is_valid() && (env::get_value(api::ENV_API_ROOT_ACCESS, config::ENABLE_ON) == config::ENABLE_OFF) {
            // Generate KMS based credentials if root access is disabled
            // and no ENV is set.
            credentials = auto_generate_root_credentials(app).await?;
        }

        if !credentials.is_valid() {
            refuse_retired_root_settings(vendor)?;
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
pub(super) fn first_start_spec(app: App) -> BootResult<Option<BootstrapSpec>> {
    let spec = s3lite_services::first_start::server::spec_from_process_env(&app.iam.active_cred.read().access_key).or_boot_error(FIRST_START_MESSAGE)?;
    if spec.is_some() {
        app.life.freeze_services();
    }
    Ok(spec)
}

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
pub(super) fn check_tls_consistency(app: App) -> BootResult<()> {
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
    in_order(vec![
        Box::pin(bootstrap_trace(app, "initGrid", async {
            init_global_grid(app, &GLOBAL_CONTEXT, &app.cells.rt.endpoints.read()).await.or_boot_error("Unable to configure server grid RPC services")
        })),
        Box::pin(bootstrap_trace(app, "initLockGrid", async {
            init_global_lock_grid(app, &GLOBAL_CONTEXT, &app.cells.rt.endpoints.read()).await.or_boot_error("Unable to configure server lock grid RPC services")
        })),
    ]).await
}

/// The surface of the web console: the directory given with `--console-dir`, or `frontend-classic/dist` when that holds a console
/// (a directory with an `index.html`). A directory that was given and holds none is a mistake worth a warning; without one
/// the console is simply not served.
pub(super) fn console_surface_for(console_dir: &str) -> Option<xhttp::Surface> {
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
async fn configure_server(app: App, factory: &'static dyn xhttp::ListenerFactory) -> BootResult<()> {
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
        tokio::spawn(serve_http(app, http_server.clone(), factory));
        set_http_server(&app.infra, &app.life, Some(http_server));
        if let Some(admin_server) = admin_server {
            tokio::spawn(serve_http(app, admin_server, factory));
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
