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

    let ep_key = endpoint.string();
    let ok = print_once.contains_key(&ep_key);
    if !ok {
        print_once.insert(ep_key.clone(), HashMap::new());
        if once {
            let m = print_once.get_mut(&ep_key).unwrap();
            *m.entry(err.to_string()).or_insert(0) += 1;
            peers_log_always_if(&ctx, Some(err), &[]);
            return;
        }
    }
    let m = print_once.get_mut(&ep_key).unwrap();
    // Once is set and we are here means error was already
    // printed once.
    if once {
        return;
    }
    // once not set, check if same error occurred 3 times in
    // a row, then make sure we print it to call attention.
    if m.get(&err.to_string()).copied().unwrap_or(0) > 2 {
        peers_log_always_if(&ctx, Some(&anyhow!("Following error has been printed {} times.. {}", m[&err.to_string()], err)), &[]);
        // Reduce the count to introduce further delay in printing
        // but let it again print after the 2th attempt
        *m.entry(err.to_string()).or_insert(0) -= 1;
        *m.entry(err.to_string()).or_insert(0) -= 1;
    }
    *m.entry(err.to_string()).or_insert(0) += 1;
}

// Cleans up tmp directory of the local disk.
pub fn bg_format_erasure_cleanup_tmp(host: RootXlStorageHost, disk_path: &str, sys_dirs: &SysDirs) {
    // Need to move temporary objects left behind from previous run of s3.lite
    // server to a unique directory under `sysMetaTmpBucket-old` to clean
    // up `sysMetaTmpBucket` for the current run.
    //
    // /disk1/.minio.sys/tmp-old/
    //  |__ 33a58b40-aecc-4c9f-a22f-ff17bfa33b62
    //  |__ e870a2c1-d09c-450c-a69c-6eaa54a89b3e
    //
    // In this example, `33a58b40-aecc-4c9f-a22f-ff17bfa33b62` directory contains
    // temporary objects from one of the previous runs of s3.lite.
    let tmp_id = must_get_uuid();
    let tmp_old = path_join(&[disk_path, &(sys_dirs.tmp().to_string() + "-old"), &tmp_id]);
    if let Err(error) = rename_all(&host, &path_join(&[disk_path, sys_dirs.tmp()]), &tmp_old, disk_path)
        && !s3lite_errkit::has(&error, &StorageError::FileNotFound) {
            storage_log_if(&GLOBAL_CONTEXT, Some(&anyhow!("unable to rename ({} -> {}) {}, drive may be faulty, please investigate",
                path_join(&[disk_path, sys_dirs.tmp()]),
                tmp_old,
                os_err_to_file_err(Some(error)).unwrap())), &[]);
        }

    if let Err(error) = make_all_directories(&host, &path_join(&[disk_path, sys_dirs.trash()]), FileMode(0o777), disk_path) {
        storage_log_if(&GLOBAL_CONTEXT, Some(&anyhow!("unable to create ({}) {}, drive may be faulty, please investigate",
            path_join(&[disk_path, sys_dirs.tmp()]),
            error)), &[]);
    }

    // Delete all temporary files created for DirectIO write check
    let files: Vec<std::path::PathBuf> = match glob::glob(&std::path::Path::new(disk_path).join(".writable-check-*.tmp").to_string_lossy()) {
        Ok(paths) => paths.filter_map(std::result::Result::ok).collect(),
        Err(_) => Vec::new(),
    };
    for file in files {
        // go removeAll(file)
        let file = file.to_string_lossy().to_string();
        tokio::task::spawn_blocking(move || {
            let _ = remove_directory_tree(&host, &file);
        });
    }

    // Remove the entire folder in case there are leftovers that didn't get cleaned up before restart.
    {
        let p = path_join(&[disk_path, &(sys_dirs.tmp().to_string() + "-old")]);
        tokio::task::spawn_blocking(move || {
            let _ = remove_directory_tree(&host, &p);
        });
    }

    // Renames and schedules for purging all bucket metacache.
    {
        let disk_path = disk_path.to_string();
        let sys_dirs = sys_dirs.clone();
        tokio::task::spawn_blocking(move || {
            let _ = rename_all_bucket_metacache(host, &disk_path, &sys_dirs);
        });
    }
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
    pub first_disk: bool,
    pub endpoints: &'a Endpoints,
    pub pool_count: usize,
    pub set_count: usize,
    pub set_drive_count: usize,
    pub deployment_id: &'a str,
}

// connect to list of endpoints and load all Erasure disk formats, validate the formats are correct
// and are in quorum, if no formats are found attempt to initialize all of them for the first
// time. additionally make sure to close all the disks used in this attempt.
pub(crate) async fn connect_load_init_formats(deps: &ObjectLayerDeps, verbose_logging: bool, storage_disks: &[Option<Arc<dyn StorageAPI>>], pool: &FormatPool<'_>) -> Result<FormatErasureV3> {
    let FormatPool { first_disk, endpoints, pool_count, set_count, set_drive_count, deployment_id } = *pool;
    // Attempt to load all `format.json` from all disks.
    let (format_configs, s_errs) = load_format_erasure_all(storage_disks, false, &deps.sys).await;

    if let Some(e) = check_disk_fatal_errs(&s_errs) {
        return Err(e);
    }

    for (i, err) in s_errs.iter().enumerate() {
        if let Some(err) = err
            && !s3lite_errkit::has(err, &StorageError::XLBackend) && !s3lite_errkit::has(err, &StorageError::UnformattedDisk) {
                if s3lite_errkit::has(err, &StorageError::DiskNotFound) && verbose_logging {
                    if deps.rt.endpoints.read().n_endpoints() > 1 {
                        logger::info("Unable to connect to %s: %v, will be retried", &[&endpoints[i].string(), &format!("{:?}", is_server_resolvable(deps.infra, &endpoints[i], Duration::from_secs(1)).await.err())]);
                    } else {
                        logger::log_fatal(err, "Unable to connect to %s: %v", &[&endpoints[i].string(), &format!("{:?}", is_server_resolvable(deps.infra, &endpoints[i], Duration::from_secs(1)).await.err())]);
                    }
                } else {
                    if deps.rt.endpoints.read().n_endpoints() > 1 {
                        logger::info("Unable to use the drive %s: %v, will be retried", &[&endpoints[i].string(), err]);
                    } else {
                        logger::log_fatal(anyhow::Error::new(RequestError::InvalidArgument), "Unable to use the drive %s: %v", &[&endpoints[i].string(), err]);
                    }
                }
            }
    }

    // Pre-emptively check if one of the formatted disks
    // is invalid. This function returns success for the
    // most part unless one of the formats is not consistent
    // with expected Erasure format. For example if a user is
    // trying to pool FS backend into an Erasure set.
    check_format_erasure_values(&format_configs, storage_disks, set_drive_count)?;

    // All disks report unformatted we should initialized everyone.
    if should_init_erasure_disks(&s_errs) && first_disk {
        logger::info("Formatting %s pool, %v set(s), %v drives per set.",
            &[&units::ordinal(pool_count as i64), &set_count, &set_drive_count]);

        // Initialize erasure code format on disks
        let format = init_format_erasure(&GLOBAL_CONTEXT, storage_disks, &FormatLayout { set_count: set_count, set_drive_count: set_drive_count, deployment_id: deployment_id }, &deps.sys).await?;

        return Ok(format);
    }

    // Return error when quorum unformatted disks - indicating we are
    // waiting for first server to be online.
    let unformatted_disks = quorum_unformatted_disks(&s_errs);
    if unformatted_disks && !first_disk {
        return Err(anyhow::Error::new(PeerError::NotFirstDisk));
    }

    // Return error when quorum unformatted disks but waiting for rest
    // of the servers to be online.
    if unformatted_disks && first_disk {
        return Err(anyhow::Error::new(PeerError::FirstDiskWait));
    }

    let format = match get_format_erasure_in_quorum(&format_configs) {
        Err(err) => {
            let mut drives_not_found = 0;
            for format in format_configs.iter() {
                if format.is_some() {
                    continue;
                }
                drives_not_found += 1;
            }
            // fmt.Errorf("%w (offline-drives=%d/%d)", err, ...): `err` (ErasureError::ReadQuorum ...) must stay in the chain, or
            // waitForFormatErasure / configRetriableErrors treat a node that starts before its peers as FATAL instead of
            // waiting (seen in the 4 node mixed run: Rust node started while 3 peers were still booting, exit 1).
            let message = format!("{} (offline-drives={}/{})", err, drives_not_found, format_configs.len());
            return Err(err.context(message));
        }
        Ok(f) => f,
    };

    if format.id.is_empty() {
        return Err(anyhow!("deployment ID missing from disk format, unable to start the server"));
    }

    Ok(format)
}

// Format disks before initialization of object layer.
pub(crate) async fn wait_for_format_erasure(deps: &ObjectLayerDeps, pool: &FormatPool<'_>) -> Result<(Vec<Option<Arc<dyn StorageAPI>>>, FormatErasureV3)> {
    let FormatPool { endpoints, set_count, set_drive_count, .. } = *pool;
    let host = deps.engine.as_ref();
    if endpoints.is_empty() || set_count == 0 || set_drive_count == 0 {
        return Err(anyhow::Error::new(RequestError::InvalidArgument));
    }

    // prepare getElapsedTime() to calculate elapsed time since we started trying formatting disks.
    // All times are rounded to avoid showing milli, micro and nano seconds
    let format_start_time = std::time::Instant::now();
    let get_elapsed_time = || -> String {
        // time.Now().Round(time.Second).Sub(formatStartTime).String()
        let secs = format_start_time.elapsed().as_secs_f64().round() as u64;
        format!("{secs}s")
    };

    let mut tries: i32 = 0;
    let mut verbose: bool = false;

    // Initialize all storage disks
    let (storage_disks, errs) = init_storage_disks_with_errors(endpoints, StorageOpts { clean_up: true, health_check: true }, host).await;

    if let Some(e) = check_disk_fatal_errs(&errs) {
        return Err(e);
    }

    // defer func() { if err == nil && format != nil { ... } }()
    let res: Result<FormatErasureV3> = async {
        let format = connect_load_init_formats(deps, false, &storage_disks, pool).await;
        if let Ok(f) = format {
            return Ok(f);
        }

        tries += 1; // tried already once

        // Wait on each try for an update.
        let mut ticker = tokio::time::interval(Duration::from_secs(1));
        ticker.tick().await; // first tick completes immediately (Go's ticker waits 1s)

        loop {
            // Only log once every 10 iterations, then reset the tries count.
            verbose = tries >= 10;
            if verbose {
                tries = 1;
            }

            let err = match connect_load_init_formats(deps, verbose, &storage_disks, pool).await {
                Ok(f) => return Ok(f),
                Err(e) => e,
            };

            tries += 1;
            if s3lite_errkit::has(&err, &PeerError::NotFirstDisk) {
                // Fresh setup, wait for first server to be up.
                logger::info("Waiting for the first server to format the drives (elapsed %s)\n", &[&get_elapsed_time()]);
            } else if s3lite_errkit::has(&err, &PeerError::FirstDiskWait) {
                // Fresh setup, wait for other servers to come up.
                logger::info("Waiting for all other servers to be online to format the drives (elapses %s)\n", &[&get_elapsed_time()]);
            } else if s3lite_errkit::has(&err, &ErasureError::ReadQuorum) {
                // no quorum available continue to wait for minimum number of servers.
                logger::info("Waiting for a minimum of %d drives to come online (elapsed %s)\n",
                    &[&(endpoints.len() / 2), &get_elapsed_time()]);
            } else if s3lite_errkit::has(&err, &ErasureError::WriteQuorum) {
                // no quorum available continue to wait for minimum number of servers.
                logger::info("Waiting for a minimum of %d drives to come online (elapsed %s)\n",
                    &[&((endpoints.len() / 2) + 1), &get_elapsed_time()]);
            } else if s3lite_errkit::has(&err, &FormatInitError::ErasureV3ThisEmpty) {
                // need to wait for this error to be healed, so continue.
            } else {
                // For all other unhandled errors we exit and fail.
                return Err(err);
            }

            tokio::select! {
                _ = ticker.tick() => {}
                _ = async { deps.life.os_signal_ch.1.lock().await.recv().await } => {
                    return Err(anyhow!("Initializing data volumes gracefully stopped"));
                }
            }
        }
    }.await;

    match res {
        Ok(format) => {
            // Assign globalDeploymentID() on first run for the
            // s3.lite server managing the first disk
            deps.rt.deployment_id_ptr.store(Some(Arc::new(format.id.clone())));
            Ok((storage_disks, format))
        }
        Err(err) => Err(err),
    }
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
