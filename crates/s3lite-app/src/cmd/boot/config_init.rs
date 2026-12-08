use crate::cmd::*;
use s3lite_api::prelude::*;
use s3lite_api::internal::http as xhttp;
use s3lite_api::internal::{auth, logger};
use s3lite_api::pkg::certs;
use s3lite_ctx::Ctx;
use s3lite_services::first_start::spec::BootstrapSpec;
use sha2::{Digest, Sha256};
use std::sync::atomic::Ordering;
use crate::cmd::boot::obj::Obj;
use crate::cmd::boot::BootWarnings;
use crate::cmd::boot::wired;
use crate::cmd::boot::init_bucket::{init_batch_jobs, init_bucket_services, warn_standard_parity};
use crate::cmd::boot::constants::FIRST_START_MESSAGE;

#[cfg(test)]
#[path = "tests/object_init.rs"]
mod object_init_tests;

/// The HTTP/1 listener preserves absolute header deadlines and renews the body read/write idle limits, so transfers may
/// outlast IdleTimeout.
pub(super) fn new_http_server(app: App, surfaces: Vec<xhttp::Surface>, get_cert: Option<certs::GetCertificateFunc>, s3: bool) -> xhttp::Server {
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
        .use_custom_logger(Arc::new(|_: &str| {})) // Turn-off random logging by standard library: log.New(io.Discard, "", 0)
        .use_source_trust(Arc::new(s3lite_http::internal::handlers::SourceTrust::from_env().0))
        .use_tcp_options(app.cells.rt.tcp_options.read().clone());

    http_server.tcp_options.trace = Some(Arc::new(move |message: &str| bootstrap_trace_msg(app, message)));
    if s3 {
        http_server.use_front_service(s3lite_s3_api::front(app));
    }
    http_server
}

/// Serves until the listener ends; a listener error is sent to the signal handler, which shuts the process down.
pub(super) async fn serve_http(app: App, http_server: Arc<xhttp::Server>, factory: &'static dyn xhttp::ListenerFactory) {
    serve_http_with_listener(app, &http_server, factory).await;
}

pub(super) async fn serve_http_with_listener(
    app: App,
    http_server: &xhttp::Server,
    factory: &dyn xhttp::ListenerFactory,
) {
    let started = http_server.initialize_with_listener(&GLOBAL_CONTEXT, |listen_addr: &str, err: &Error| {
        boot_log_if(&GLOBAL_CONTEXT, Some(&anyhow!("Unable to listen on `{listen_addr}`: {err}")), &[]);
    }, factory).await;
    let ended = match started {
        Ok(serve_fn) => serve_fn().await,
        Err(error) => Err(error),
    };
    let _ = ended.map_err(|error| {
        let _ = app.life.http_server_error_ch.0.send(error);
    });
}

/// S13: in a distributed setup, validate the setup and configuration against the peers.
pub(crate) async fn verify_system_config(app: App) -> BootResult<()> {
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
pub(super) async fn new_object_layer(app: App) -> BootResult<Obj> {
    bootstrap_trace(app, "newObjectLayer", async {
        create_object_layer(app, &GLOBAL_CONTEXT, app.cells.rt.endpoints.read().clone()).await.or_boot_error("Unable to initialize the object layer")
    }).await
}

/// S16: the hashed node names (deployment id known now).
pub(super) fn set_node_names_hex(app: App) {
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
pub(super) async fn wait_for_quorum(app: App, new_object: &Obj) {
    let probe = || async { new_object.health(&Ctx::background(), HealthOptions { no_logging: true, ..Default::default() }).await };
    bootstrap_trace(app, "waitForQuorum", until_read_healthy(probe)).await;
}

/// Probes the object layer until it reports read quorum, with a random pause of less than a second between the probes.
pub(crate) async fn until_read_healthy<Probe, Outcome>(mut probe: Probe)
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
pub(super) async fn init_server_config(app: App, new_object: &Obj) -> BootResult<Option<Error>> {
    let error = bootstrap_trace(app, "initServerConfig", async {
        initialize_server_config(app, GLOBAL_CONTEXT.clone(), new_object.clone()).await.err()
    }).await;
    error.map(config_init_failure).transpose()
}

/// A config error that is the user's to fix ends the server; anything else is logged and carried on.
pub(crate) fn config_init_failure(error: Error) -> BootResult<Error> {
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

pub(crate) fn warn_default_credentials(app: App, warnings: &BootWarnings) {
    if app.iam.active_cred.read().equal(&auth::default_credentials()) {
        warnings.push(&format!("Detected default credentials '{}', we recommend that you change these values with 'S3LITE_ROOT_USER' and 'S3LITE_ROOT_PASSWORD' environment variables",
            app.iam.active_cred.read()));
    }
}

// --------------------------------------------------------------------------------------------------------------- S19-S21

/// S19: users, credentials and policies in the background right after the config has initialized.
pub(super) fn spawn_iam(app: App, new_object: Obj, env_bootstrap: Option<BootstrapSpec>) {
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
pub(super) fn spawn_background_init(app: App, new_object: Obj, warnings: BootWarnings, err: Option<Error>) {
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
