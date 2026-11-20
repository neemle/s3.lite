//! PORT OF go-src/cmd/prepare-storage.go (327 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::domain::kernel::units;
use s3lite_urlkit as url;
use crate::internal::http as xhttp;
use crate::internal::logger;


// var printEndpointError = func() func(Endpoint, error, bool) { ... }()
pub(crate) fn print_endpoint_error(runtime: &RuntimeState, endpoint: &Endpoint, err: &Error, once: bool) {
    let req_info = Arc::new(logger::ReqInfo::default());
    req_info.append_tags("endpoint", &endpoint.string());
    let ctx = logger::set_req_info(&GLOBAL_CONTEXT, req_info);
    let mut print_once = runtime.print_endpoint_error_state.lock();

    let endpoint_key = endpoint.string();
    let seen_before = print_once.contains_key(&endpoint_key);
    if !seen_before {
        print_once.insert(endpoint_key.clone(), HashMap::new());
        if once {
            let error_counts = print_once.get_mut(&endpoint_key).unwrap();
            *error_counts.entry(err.to_string()).or_insert(0) += 1;
            peers_log_always_if(&ctx, Some(err), &[]);
            return;
        }
    }
    let error_counts = print_once.get_mut(&endpoint_key).unwrap();
    // Once is set and we are here means error was already
    // printed once.
    if once {
        return;
    }
    // once not set, check if same error occurred 3 times in
    // a row, then make sure we print it to call attention.
    if error_counts.get(&err.to_string()).copied().unwrap_or(0) > 2 {
        peers_log_always_if(&ctx, Some(&anyhow!("Following error has been printed {} times.. {}", error_counts[&err.to_string()], err)), &[]);
        // Reduce the count to introduce further delay in printing
        // but let it again print after the 2th attempt
        *error_counts.entry(err.to_string()).or_insert(0) -= 2;
    }
    *error_counts.entry(err.to_string()).or_insert(0) += 1;
}

/// Cleans up the tmp directory of one local drive at startup.
struct DriveTmpCleanup<'a> {
    host: RootXlStorageHost,
    disk_path: &'a str,
    sys_dirs: &'a SysDirs,
}

impl DriveTmpCleanup<'_> {
    fn tmp_old_path(&self) -> String {
        path_join(&[self.disk_path, &(self.sys_dirs.tmp().to_string() + "-old")])
    }

    // Need to move temporary objects left behind from previous run of s3.lite server to a unique directory under
    // `sysMetaTmpBucket-old` to clean up `sysMetaTmpBucket` for the current run.
    //
    // /disk1/<system directory>/tmp-old/
    //  |__ 33a58b40-aecc-4c9f-a22f-ff17bfa33b62
    //  |__ e870a2c1-d09c-450c-a69c-6eaa54a89b3e
    //
    // In this example, `33a58b40-aecc-4c9f-a22f-ff17bfa33b62` directory contains
    // temporary objects from one of the previous runs of s3.lite.
    fn move_tmp_aside(&self) {
        let tmp_path = path_join(&[self.disk_path, self.sys_dirs.tmp()]);
        let tmp_old = path_join(&[&self.tmp_old_path(), &must_get_uuid()]);
        let Err(error) = rename_all(&self.host, &tmp_path, &tmp_old, self.disk_path) else {
            return;
        };
        if !s3lite_errkit::has(&error, &StorageError::FileNotFound) {
            storage_log_if(&GLOBAL_CONTEXT, Some(&anyhow!("unable to rename ({} -> {}) {}, drive may be faulty, please investigate",
                tmp_path,
                tmp_old,
                os_err_to_file_err(Some(error)).unwrap())), &[]);
        }
    }

    fn make_trash_directory(&self) {
        let trash = path_join(&[self.disk_path, self.sys_dirs.trash()]);
        if let Err(error) = make_all_directories(&self.host, &trash, FileMode(0o777), self.disk_path) {
            storage_log_if(&GLOBAL_CONTEXT, Some(&anyhow!("unable to create ({}) {}, drive may be faulty, please investigate",
                path_join(&[self.disk_path, self.sys_dirs.tmp()]),
                error)), &[]);
        }
    }

    /// Deletes all temporary files created for the DirectIO write check.
    fn remove_writable_check_files(&self) {
        let pattern = std::path::Path::new(self.disk_path).join(".writable-check-*.tmp").to_string_lossy().to_string();
        let files: Vec<std::path::PathBuf> = glob::glob(&pattern).map(|paths| paths.filter_map(std::result::Result::ok).collect()).unwrap_or_default();
        for file in files {
            self.remove_in_background(file.to_string_lossy().to_string());
        }
    }

    fn remove_in_background(&self, path: String) {
        let host = self.host;
        tokio::task::spawn_blocking(move || {
            let _ = remove_directory_tree(&host, &path);
        });
    }

    /// Renames and schedules for purging all bucket metacache.
    fn purge_bucket_metacache(&self) {
        let (host, disk_path, sys_dirs) = (self.host, self.disk_path.to_string(), self.sys_dirs.clone());
        tokio::task::spawn_blocking(move || {
            let _ = rename_all_bucket_metacache(host, &disk_path, &sys_dirs);
        });
    }

    fn run(&self) {
        self.move_tmp_aside();
        self.make_trash_directory();
        self.remove_writable_check_files();
        // Remove the entire folder in case there are leftovers that didn't get cleaned up before restart.
        self.remove_in_background(self.tmp_old_path());
        self.purge_bucket_metacache();
    }
}

// Cleans up tmp directory of the local disk.
pub(crate) fn bg_format_erasure_cleanup_tmp(host: RootXlStorageHost, disk_path: &str, sys_dirs: &SysDirs) {
    DriveTmpCleanup { host, disk_path, sys_dirs }.run();
}

// isServerResolvable - checks if the endpoint is resolvable
// by sending a naked HTTP request with liveness checks.
pub(crate) async fn is_server_resolvable(infra: &InfraState, endpoint: &Endpoint, timeout: Duration) -> Result<()> {
    let server_url = url::URL {
        scheme: endpoint.scheme.clone(),
        host: endpoint.host.clone(),
        path: path_join(&[HEALTH_CHECK_PATH_PREFIX, HEALTH_CHECK_LIVENESS_PATH]),
        ..Default::default()
    };

    let transport = infra.internode_transport.read().clone().unwrap_or_else(|| xhttp::DEFAULT_TRANSPORT.clone());

    let ctx = GLOBAL_CONTEXT.with_timeout(timeout);

    // Indicate that the liveness check for a peer call
    let req = http::Request::get(server_url.string()).header(xhttp::SRV_PEER_CALL, "true").body(Bytes::new())?;

    xhttp::round_trip_ctx(&*transport, &ctx, req).await?;

    ctx.cancel();
    Ok(())
}

/// The pool a format run is for: its endpoints, its shape and the deployment ID it joins (a parameter bundle of
/// `waitForFormatErasure` / `connectLoadInitFormats`).
#[derive(Clone, Copy)]
pub(crate) struct FormatPool<'a> {
    pub(crate) first_disk: bool,
    pub(crate) endpoints: &'a Endpoints,
    pub(crate) pool_count: usize,
    pub(crate) set_count: usize,
    pub(crate) set_drive_count: usize,
    pub(crate) deployment_id: &'a str,
}

impl FormatPool<'_> {
    /// Reports why the drive in slot `index` of the pool cannot be used; a single-endpoint deployment treats that as fatal.
    async fn log_drive_error(&self, deps: &ObjectLayerDeps, verbose_logging: bool, index: usize, drive_err: &Error) {
        if s3lite_errkit::has(drive_err, &StorageError::XLBackend) || s3lite_errkit::has(drive_err, &StorageError::UnformattedDisk) {
            return;
        }
        let endpoint = &self.endpoints[index];
        let retriable = deps.rt.endpoints.read().n_endpoints() > 1;
        if verbose_logging && s3lite_errkit::has(drive_err, &StorageError::DiskNotFound) {
            let resolvable = format!("{:?}", is_server_resolvable(deps.infra, endpoint, Duration::from_secs(1)).await.err());
            if retriable {
                logger::info("Unable to connect to %s: %v, will be retried", &[&endpoint.string(), &resolvable]);
            } else {
                logger::log_fatal(drive_err, "Unable to connect to %s: %v", &[&endpoint.string(), &resolvable]);
            }
        } else if retriable {
            logger::info("Unable to use the drive %s: %v, will be retried", &[&endpoint.string(), drive_err]);
        } else {
            logger::log_fatal(anyhow::Error::new(RequestError::InvalidArgument), "Unable to use the drive %s: %v", &[&endpoint.string(), drive_err]);
        }
    }

    /// Reports the drives of the pool that cannot be used.
    async fn log_drive_errors(&self, deps: &ObjectLayerDeps, verbose_logging: bool, drive_errs: &[Option<Error>]) {
        for (index, drive_err) in drive_errs.iter().enumerate() {
            if let Some(drive_err) = drive_err {
                self.log_drive_error(deps, verbose_logging, index, drive_err).await;
            }
        }
    }
}

// The quorum error, with the count of the drives that did not answer.
// fmt.Errorf("%w (offline-drives=%d/%d)", err, ...): `err` (ErasureError::ReadQuorum ...) must stay in the chain, or
// waitForFormatErasure / configRetriableErrors treat a node that starts before its peers as FATAL instead of
// waiting (seen in the 4 node mixed run: Rust node started while 3 peers were still booting, exit 1).
fn offline_drives_error(quorum_error: Error, format_configs: &[Option<FormatErasureV3>]) -> Error {
    let drives_not_found = format_configs.iter().filter(|format| format.is_none()).count();
    let message = format!("{} (offline-drives={}/{})", quorum_error, drives_not_found, format_configs.len());
    quorum_error.context(message)
}

// connect to list of endpoints and load all Erasure disk formats, validate the formats are correct
// and are in quorum, if no formats are found attempt to initialize all of them for the first
// time. additionally make sure to close all the disks used in this attempt.
pub(crate) async fn connect_load_init_formats(deps: &ObjectLayerDeps, verbose_logging: bool, storage_disks: &[Option<Arc<dyn StorageAPI>>], pool: &FormatPool<'_>) -> Result<FormatErasureV3> {
    // Attempt to load all `format.json` from all disks.
    let (format_configs, drive_errs) = load_format_erasure_all(storage_disks, false, &deps.sys).await;
    if let Some(fatal) = check_disk_fatal_errs(&drive_errs) {
        return Err(fatal);
    }
    pool.log_drive_errors(deps, verbose_logging, &drive_errs).await;

    // Pre-emptively check if one of the formatted disks
    // is invalid. This function returns success for the
    // most part unless one of the formats is not consistent
    // with expected Erasure format. For example if a user is
    // trying to pool FS backend into an Erasure set.
    check_format_erasure_values(&format_configs, storage_disks, pool.set_drive_count)?;

    // All disks report unformatted we should initialized everyone.
    if should_init_erasure_disks(&drive_errs) && pool.first_disk {
        logger::info("Formatting %s pool, %v set(s), %v drives per set.",
            &[&units::ordinal(pool.pool_count as i64), &pool.set_count, &pool.set_drive_count]);
        // Initialize erasure code format on disks
        let layout = FormatLayout { set_count: pool.set_count, set_drive_count: pool.set_drive_count, deployment_id: pool.deployment_id };
        return init_format_erasure(&GLOBAL_CONTEXT, storage_disks, &layout, &deps.sys).await;
    }

    // Return error when quorum unformatted disks: waiting for the first server to be online, or, on the first
    // server, for the rest of the servers to be online.
    if quorum_unformatted_disks(&drive_errs) {
        return Err(anyhow::Error::new(if pool.first_disk { PeerError::FirstDiskWait } else { PeerError::NotFirstDisk }));
    }

    let format = get_format_erasure_in_quorum(&format_configs).map_err(|quorum_error| offline_drives_error(quorum_error, &format_configs))?;
    if format.format_meta_v1.id.is_empty() {
        return Err(anyhow!("deployment ID missing from disk format, unable to start the server"));
    }
    Ok(format)
}

/// Logs why the format run is still waiting; any error that waiting cannot cure ends the run.
fn log_format_wait(wait_error: Error, endpoint_count: usize, started: std::time::Instant) -> Result<()> {
    // time.Now().Round(time.Second).Sub(formatStartTime).String(): rounded, to avoid showing milli, micro and nano seconds
    let elapsed = format!("{}s", started.elapsed().as_secs_f64().round() as u64);
    if s3lite_errkit::has(&wait_error, &PeerError::NotFirstDisk) {
        // Fresh setup, wait for first server to be up.
        logger::info("Waiting for the first server to format the drives (elapsed %s)\n", &[&elapsed]);
    } else if s3lite_errkit::has(&wait_error, &PeerError::FirstDiskWait) {
        // Fresh setup, wait for other servers to come up.
        logger::info("Waiting for all other servers to be online to format the drives (elapses %s)\n", &[&elapsed]);
    } else if s3lite_errkit::has(&wait_error, &ErasureError::ReadQuorum) {
        // no quorum available continue to wait for minimum number of servers.
        logger::info("Waiting for a minimum of %d drives to come online (elapsed %s)\n", &[&(endpoint_count / 2), &elapsed]);
    } else if s3lite_errkit::has(&wait_error, &ErasureError::WriteQuorum) {
        logger::info("Waiting for a minimum of %d drives to come online (elapsed %s)\n", &[&((endpoint_count / 2) + 1), &elapsed]);
    } else if !s3lite_errkit::has(&wait_error, &FormatInitError::ErasureV3ThisEmpty) {
        // For all other unhandled errors we exit and fail; ErasureV3ThisEmpty needs to be healed, so wait on.
        return Err(wait_error);
    }
    Ok(())
}

/// Loads the formats until they are in quorum, retrying once a second while the peers come up.
async fn load_formats_when_ready(deps: &ObjectLayerDeps, pool: &FormatPool<'_>, storage_disks: &[Option<Arc<dyn StorageAPI>>], started: std::time::Instant) -> Result<FormatErasureV3> {
    if let Ok(format) = connect_load_init_formats(deps, false, storage_disks, pool).await {
        return Ok(format);
    }

    let mut tries: i32 = 1; // tried already once
    // Wait on each try for an update.
    let mut ticker = tokio::time::interval(Duration::from_secs(1));
    ticker.tick().await; // first tick completes immediately (Go's ticker waits 1s)
    loop {
        // Only log once every 10 iterations, then reset the tries count.
        let verbose = tries >= 10;
        if verbose {
            tries = 1;
        }
        match connect_load_init_formats(deps, verbose, storage_disks, pool).await {
            Ok(format) => return Ok(format),
            Err(wait_error) => log_format_wait(wait_error, pool.endpoints.len(), started)?,
        }
        tries += 1;
        tokio::select! {
            _ = ticker.tick() => {}
            _ = async { deps.life.os_signal_ch.1.lock().await.recv().await } => {
                return Err(anyhow!("Initializing data volumes gracefully stopped"));
            }
        }
    }
}

// Format disks before initialization of object layer.
pub(crate) async fn wait_for_format_erasure(deps: &ObjectLayerDeps, pool: &FormatPool<'_>) -> Result<(Vec<Option<Arc<dyn StorageAPI>>>, FormatErasureV3)> {
    if pool.endpoints.is_empty() || pool.set_count == 0 || pool.set_drive_count == 0 {
        return Err(anyhow::Error::new(RequestError::InvalidArgument));
    }

    // Elapsed times are rounded to avoid showing milli, micro and nano seconds
    let started = std::time::Instant::now();
    // Initialize all storage disks
    let (storage_disks, drive_errs) = init_storage_disks_with_errors(pool.endpoints, StorageOpts { clean_up: true, health_check: true }, deps.engine.as_ref()).await;
    if let Some(fatal) = check_disk_fatal_errs(&drive_errs) {
        return Err(fatal);
    }

    let format = load_formats_when_ready(deps, pool, &storage_disks, started).await?;
    // Assign globalDeploymentID() on first run for the
    // s3.lite server managing the first disk
    deps.rt.deployment_id_ptr.store(Some(Arc::new(format.format_meta_v1.id.clone())));
    Ok((storage_disks, format))
}

// Format initialisation failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub(crate) enum FormatInitError {
    /// Following error message is added to fix a regression in release
    /// RELEASE.2018-03-16T22-52-12Z after migrating v1 to v2 to v3. This
    /// migration failed to capture '.This' field properly which indicates
    /// the disk UUID association. Below error message is returned when
    /// we see this situation in format.json, for more info refer
    /// upstream issue 5667
    #[error("Erasure format version 3 has This field empty")]
    ErasureV3ThisEmpty,
}

#[cfg(test)]
#[path = "prepare_storage_tests.rs"]
mod prepare_storage_tests;
