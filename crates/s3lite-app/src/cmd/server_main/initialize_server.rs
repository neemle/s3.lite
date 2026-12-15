use crate::cmd::*;
use s3lite_api::prelude::*;
use s3lite_api::internal::logger;
use std::sync::atomic::Ordering;
use s3lite_ctx::Ctx;
use s3lite_api::internal::config::notify;
use s3lite_time::Timestamp;
use s3lite_kernel::domain::kernel::vendor::Vendor;
use s3lite_api::s3_client::pkg::set;
use std::future::Future;
use std::pin::{Pin, pin};
use crate::cmd::server_main::IoWriteCloser;
use crate::cmd::server_main::OsStderr;

pub(crate) async fn initialize_server_config(app: App, ctx: Ctx, new_object: Arc<dyn ObjectLayer>) -> Result<()> {
    let t1 = std::time::Instant::now();

    loop {
        // select { case <-ctx.Done(): ...; default: }
        if ctx.err().is_some() {
            // Retry was canceled successfully.
            return Err(anyhow!("Initializing sub-systems stopped gracefully {}", ctx.err().unwrap()));
        }

        // These messages only meant primarily for distributed setup, so only log during distributed setup.
        if app.cells.rt.is_dist_erasure.load(Ordering::SeqCst) {
            logger::info("Waiting for all s3.lite subsystems to initialize...", &[]);
        }

        // Upon success migrating the config, initialize all sub-systems
        // if all sub-systems initialized successfully return right away
        let error = init_config_subsystem(app, ctx.clone(), new_object.clone()).await;
        let error = match error {
            Ok(()) => {
                // All successful return.
                if app.cells.rt.is_dist_erasure.load(Ordering::SeqCst) {
                    // These messages only meant primarily for distributed setup, so only log during distributed setup.
                    logger::info("All s3.lite subsystems initialized successfully in %s", &[&format!("{:?}", t1.elapsed())]);
                }
                return Ok(());
            }
            Err(init_error) => init_error,
        };

        if config_retriable_errors(Some(&error)) {
            logger::info("Waiting for all s3.lite subsystems to initialize; possible cause: %v", &[&error]);
            tokio::time::sleep(Duration::from_secs_f64(rand::random::<f64>() * 5.0)).await;
            continue;
        }

        // Any other unhandled return right here.
        return Err(error.context("Unable to initialize sub-systems"));
    }
}

pub(crate) async fn init_config_subsystem(app: App, ctx: Ctx, new_object: Arc<dyn ObjectLayer>) -> Result<()> {
    // %w is used by all error returns here to make sure
    // we wrap the underlying error, make sure when you
    // are modifying this code that you do so, if and when
    // you want to add extra context to your error. This
    // ensures top level retry works accordingly.

    // Initialize config system.
    let cfg_sys = new_config_sys_with(app);
    if let Err(error) = cfg_sys.initialize(&*new_object).await {
        // Do not use fatalServerConfigError here: existing config.Err values
        // retain the historical log-and-continue behavior at this boundary.
        let is_migration_err = s3lite_errkit::find::<_, notify::LegacyDatabaseTargetError>(&error).is_some();
        if config_retriable_errors(Some(&error)) || is_migration_err {
            return Err(error.context("Unable to initialize config system"));
        }

        // Any other config errors we simply print a message and proceed forward.
        config_log_if(&ctx, Some(&error.context("Unable to initialize config, some features may be missing")), &[]);
    }

    Ok(())
}

pub(crate) fn set_global_internode_interface(app: App, interface_name: &str) {
    app.infra.internode_interface_once.call_once(|| {
        let name = if interface_name.is_empty() { interface_of_ip(&local_node_ip(app)) } else { Some(interface_name.to_string()) };
        *app.infra.internode_interface.write() = name.unwrap_or_default();
    });
}

/// The name of the last network interface that has the address `ip`.
pub(crate) fn interface_of_ip(ip: &str) -> Option<String> {
    let interfaces = if_addrs::get_if_addrs().unwrap_or_default();
    interfaces.into_iter().rfind(|interface| interface.ip().to_string() == ip).map(|interface| interface.name)
}

/// The IP address of the local node: its host when that is an address, else the first address the host resolves to
/// (the loopback when the node has no host or it does not resolve).
pub(crate) fn local_node_ip(app: App) -> String {
    let (host, _) = must_split_host_port(&app.cells.rt.local_node_name.read());
    if host.is_empty() {
        return "127.0.0.1".to_string();
    }
    if host.parse::<std::net::IpAddr>().is_ok() {
        return host;
    }
    let resolved = s3lite_rt::block_on(GLOBAL_DNS_CACHE.lookup_host_within(&host, Duration::from_secs(2)));
    resolved.ok().and_then(|addresses| addresses.into_iter().next()).unwrap_or("127.0.0.1".to_string())
}

// Return the list of address that s3.lite server needs to listen on:
//   - Returning 127.0.0.1 is necessary so the server can send
//     requests to its own local S3 API.
//   - The returned List needs to be deduplicated as well.
pub(crate) fn get_server_listen_addrs(app: App) -> Vec<String> {
    let srv_addr = app.cells.rt.srv_addr.read().clone();
    let (host, _) = must_split_host_port(&srv_addr);
    // Unable to lookup host in 2-secs, let it fail later anyways.
    let resolved = (!host.is_empty()).then(|| s3lite_rt::block_on(GLOBAL_DNS_CACHE.lookup_host_within(&host, Duration::from_secs(2)))).and_then(Result::ok);
    listen_addresses(&LOCAL_LOOPBACKS.to_slice(), &app.cells.rt.srv_port.read(), &srv_addr, resolved.as_deref())
}

/// The addresses to listen on, without duplicates: the port on every loopback address (the server calls its own S3 API through
/// them), then the port on every address the host of the server address resolves to, or the server address itself when it has no
/// host or the host did not resolve.
pub(crate) fn listen_addresses(loopbacks: &[String], port: &str, srv_addr: &str, resolved_host: Option<&[String]>) -> Vec<String> {
    let mut addrs = set::new_string_set();
    for loopback in loopbacks {
        addrs.add_entry(&net_join_host_port(loopback, port));
    }
    match resolved_host {
        Some(addresses) => {
            for address in addresses {
                addrs.add_entry(&net_join_host_port(address, port));
            }
        }
        None => addrs.add_entry(srv_addr.to_string()),
    }
    addrs.to_slice()
}

pub(super) fn net_join_host_port(host: &str, port: &str) -> String {
    if host.contains(':') {
        return format!("[{host}]:{port}");
    }
    format!("{host}:{port}")
}

/// The log output of the server: standard error, or rotating files in the directory of `--log-dir`.
pub(crate) fn initialize_log_rotate(ctx: &StartArgs) -> Result<Arc<dyn IoWriteCloser>> {
    if ctx.log_dir.is_empty() {
        return Ok(Arc::new(OsStderr));
    }
    let directory = std::path::absolute(&ctx.log_dir)?.to_string_lossy().to_string();
    let file_name_func = ctx.log_prefix.clone().map(|prefix| -> Arc<dyn Fn() -> String + Send + Sync> {
        Arc::new(move || format!("{prefix}-{:X}.log", Timestamp::now().timestamp_nanos_opt().unwrap_or(0)))
    });

    let output = logger::new_dir(logger::Options {
        directory,
        maximum_file_size: ctx.log_size,
        compress: ctx.log_compress,
        file_name_func,
        ..Default::default()
    })?;
    logger::enable_json();
    Ok(output)
}

// serverMain handles the 's3lite server' command: the signal handlers start, the boot (stages S1-S14) and the run (S15-S21) go on
// until a signal or an error of the listener stops the server; the exit status of the process is returned.
pub(crate) async fn server_main(app: App, handles: &RootHandles, ctx: &StartArgs) -> i32 {
    tokio::spawn(OsSignalListener::new(app, std::process::id(), s3lite_api::pkg::certs::sighup_reloads_certs).listen());
    let stop = ProcessStop::new(app, handles.clone());
    let stopped = tokio::spawn(async move { handle_signals(app, &stop).await });
    let boot = pin!(async { build(app, ctx, handles).await?.run().await });
    supervise(boot, stopped).await
}

/// Waits for the boot to end or for the signal handler to report the stop, whichever comes first; the status of the process.
/// A boot that fails is reported and the process ends with status 1.
pub(crate) async fn supervise(boot: Pin<&mut dyn Future<Output = BootResult<()>>>, mut stopped: tokio::task::JoinHandle<i32>) -> i32 {
    let booted = tokio::select! {
        status = &mut stopped => return status.unwrap_or(1),
        booted = boot => booted,
    };
    match booted {
        Ok(()) => stopped.await.unwrap_or(1),
        Err(error) => {
            error.report();
            1
        }
    }
}

// The one place that names the `s3lite-v1-*` crates: what the server takes from them instead of its own code.
fn with_v1_formats(deps: &ObjectLayerDeps) -> Arc<ObjectLayerDeps> {
    let shard_format = Some(Arc::new(s3lite_v1_shards::V1Shards) as _);
    Arc::new(ObjectLayerDeps { shard_format, ..deps.clone() })
}

// Initialize object layer with the supplied disks, objectLayer is nil upon any error.
pub(crate) async fn create_object_layer(app: &'static AppState, ctx: &Ctx, endpoint_server_pools: EndpointServerPools) -> Result<Arc<dyn ObjectLayer>> {
    let deps = with_v1_formats(&ObjectLayerDeps::from_state(app));
    refuse_foreign_volumes(&endpoint_server_pools, &deps.sys, s3lite_kernel::domain::kernel::vendor::active())?;
    let parts = new_erasure_server_pools(ctx, endpoint_server_pools, deps).await?;
    Ok(parts.install(app))
}

// A local drive whose root holds a system volume of another vendor name (any `.<name>.sys` directory other than the active
// one: data written under another VENDOR_COMPAT) is refused before anything is written: the operator has to start with the
// VENDOR_COMPAT of that data, the drive is never formatted anew or read under another name behind the back of the existing data.
pub(crate) fn refuse_foreign_volumes(pools: &EndpointServerPools, sys_dirs: &SysDirs, vendor: &Vendor) -> Result<()> {
    for path in pools.local_disks_paths() {
        let root = std::path::Path::new(&path);
        if let Some(found) = s3lite_kernel::domain::kernel::sysdirs::foreign_sys_dir(root, sys_dirs) {
            return Err(anyhow!(s3lite_kernel::domain::kernel::sysdirs::foreign_sys_dir_message(root, &found, sys_dirs, vendor)));
        }
    }
    Ok(())
}
