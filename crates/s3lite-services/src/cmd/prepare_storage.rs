//! PORT OF go-src/cmd/prepare-storage.go (327 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use once_cell::sync::Lazy;
use s3lite_erasure::env::EngineHost;
use crate::vendor::errors;
use crate::domain::kernel::units;
use crate::vendor::net_http as http;
use s3lite_urlkit as url;
use crate::internal::http as xhttp;
use crate::internal::logger;


// var printEndpointError = func() func(Endpoint, error, bool) { ... }()
pub fn printEndpointError(rt: &RuntimeState, endpoint: &Endpoint, err: &Error, once: bool) {
    let reqInfo = Arc::new(logger::ReqInfo::default());
    reqInfo.AppendTags("endpoint", &endpoint.String());
    let ctx = logger::SetReqInfo(&GlobalContext, reqInfo);
    let mut printOnce = rt.print_endpoint_error_state.lock();

    let epKey = endpoint.String();
    let ok = printOnce.contains_key(&epKey);
    if !ok {
        printOnce.insert(epKey.clone(), HashMap::new());
        if once {
            let m = printOnce.get_mut(&epKey).unwrap();
            *m.entry(err.to_string()).or_insert(0) += 1;
            peersLogAlwaysIf(&ctx, Some(err), &[]);
            return;
        }
    }
    let m = printOnce.get_mut(&epKey).unwrap();
    // Once is set and we are here means error was already
    // printed once.
    if once {
        return;
    }
    // once not set, check if same error occurred 3 times in
    // a row, then make sure we print it to call attention.
    if m.get(&err.to_string()).copied().unwrap_or(0) > 2 {
        peersLogAlwaysIf(&ctx, Some(&anyhow!("Following error has been printed {} times.. {}", m[&err.to_string()], err)), &[]);
        // Reduce the count to introduce further delay in printing
        // but let it again print after the 2th attempt
        *m.entry(err.to_string()).or_insert(0) -= 1;
        *m.entry(err.to_string()).or_insert(0) -= 1;
    }
    *m.entry(err.to_string()).or_insert(0) += 1;
}

// Cleans up tmp directory of the local disk.
pub fn bgFormatErasureCleanupTmp(host: RootXlStorageHost, diskPath: &str, sys: &SysDirs) {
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
    let tmpID = mustGetUUID();
    let tmpOld = pathJoin(&[diskPath, &(sys.tmp().to_string() + "-old"), &tmpID]);
    if let Err(err) = renameAll(&host, &pathJoin(&[diskPath, sys.tmp()]), &tmpOld, diskPath) {
        if !s3lite_errkit::has(&err, &StorageError::FileNotFound) {
            storageLogIf(&GlobalContext, Some(&anyhow!("unable to rename ({} -> {}) {}, drive may be faulty, please investigate",
                pathJoin(&[diskPath, sys.tmp()]),
                tmpOld,
                osErrToFileErr(Some(err)).unwrap())), &[]);
        }
    }

    if let Err(err) = mkdirAll(&host, &pathJoin(&[diskPath, sys.trash()]), FileMode(0o777), diskPath) {
        storageLogIf(&GlobalContext, Some(&anyhow!("unable to create ({}) {}, drive may be faulty, please investigate",
            pathJoin(&[diskPath, sys.tmp()]),
            err)), &[]);
    }

    // Delete all temporary files created for DirectIO write check
    let files: Vec<std::path::PathBuf> = match glob::glob(&std::path::Path::new(diskPath).join(".writable-check-*.tmp").to_string_lossy()) {
        Ok(paths) => paths.filter_map(|p| p.ok()).collect(),
        Err(_) => Vec::new(),
    };
    for file in files {
        // go removeAll(file)
        let file = file.to_string_lossy().to_string();
        tokio::task::spawn_blocking(move || {
            let _ = removeAll(&host, &file);
        });
    }

    // Remove the entire folder in case there are leftovers that didn't get cleaned up before restart.
    {
        let p = pathJoin(&[diskPath, &(sys.tmp().to_string() + "-old")]);
        tokio::task::spawn_blocking(move || {
            let _ = removeAll(&host, &p);
        });
    }

    // Renames and schedules for purging all bucket metacache.
    {
        let diskPath = diskPath.to_string();
        let sys = sys.clone();
        tokio::task::spawn_blocking(move || {
            let _ = renameAllBucketMetacache(host, &diskPath, &sys);
        });
    }
}

// isServerResolvable - checks if the endpoint is resolvable
// by sending a naked HTTP request with liveness checks.
pub async fn isServerResolvable(infra: &InfraState, endpoint: &Endpoint, timeout: Duration) -> Result<()> {
    let serverURL = url::URL {
        Scheme: endpoint.Scheme.clone(),
        Host: endpoint.Host.clone(),
        Path: pathJoin(&[healthCheckPathPrefix, healthCheckLivenessPath]),
        ..Default::default()
    };

    let httpClient = http::Client {
        Transport: Some(xhttp::IntoNetRoundTripper::into_round_tripper(infra.internode_transport.read().clone())),
        ..Default::default()
    };

    let ctx = GlobalContext.with_timeout(timeout);

    let mut req = http::NewRequestWithContext(&ctx, http::MethodGet, &serverURL.String(), None)?;
    // Indicate that the liveness check for a peer call
    req.Header.Set(xhttp::SrvPeerCall, "true");

    let resp = httpClient.Do(req).await?;
    xhttp::DrainBody(Some(Box::new(resp.Body)));

    ctx.cancel();
    Ok(())
}

/// The pool a format run is for: its endpoints, its shape and the deployment ID it joins (a parameter bundle of
/// `waitForFormatErasure` / `connectLoadInitFormats`).
#[derive(Clone, Copy)]
pub struct FormatPool<'a> {
    pub firstDisk: bool,
    pub endpoints: &'a Endpoints,
    pub poolCount: usize,
    pub setCount: usize,
    pub setDriveCount: usize,
    pub deploymentID: &'a str,
}

// connect to list of endpoints and load all Erasure disk formats, validate the formats are correct
// and are in quorum, if no formats are found attempt to initialize all of them for the first
// time. additionally make sure to close all the disks used in this attempt.
pub async fn connectLoadInitFormats(deps: &ObjectLayerDeps, verboseLogging: bool, storageDisks: &[Option<Arc<dyn StorageAPI>>], pool: &FormatPool<'_>) -> Result<formatErasureV3> {
    let FormatPool { firstDisk, endpoints, poolCount, setCount, setDriveCount, deploymentID } = *pool;
    // Attempt to load all `format.json` from all disks.
    let (formatConfigs, sErrs) = loadFormatErasureAll(storageDisks, false, &deps.sys).await;

    if let Some(e) = checkDiskFatalErrs(&sErrs) {
        return Err(e);
    }

    for (i, err) in sErrs.iter().enumerate() {
        if let Some(err) = err {
            if !s3lite_errkit::has(err, &StorageError::XLBackend) && !s3lite_errkit::has(err, &StorageError::UnformattedDisk) {
                if s3lite_errkit::has(err, &StorageError::DiskNotFound) && verboseLogging {
                    if deps.rt.endpoints.read().NEndpoints() > 1 {
                        logger::Info("Unable to connect to %s: %v, will be retried", &[&endpoints[i].String(), &format!("{:?}", isServerResolvable(deps.infra, &endpoints[i], Duration::from_secs(1)).await.err())]);
                    } else {
                        logger::Fatal(err, "Unable to connect to %s: %v", &[&endpoints[i].String(), &format!("{:?}", isServerResolvable(deps.infra, &endpoints[i], Duration::from_secs(1)).await.err())]);
                    }
                } else {
                    if deps.rt.endpoints.read().NEndpoints() > 1 {
                        logger::Info("Unable to use the drive %s: %v, will be retried", &[&endpoints[i].String(), err]);
                    } else {
                        logger::Fatal(&anyhow::Error::new(RequestError::InvalidArgument), "Unable to use the drive %s: %v", &[&endpoints[i].String(), err]);
                    }
                }
            }
        }
    }

    // Pre-emptively check if one of the formatted disks
    // is invalid. This function returns success for the
    // most part unless one of the formats is not consistent
    // with expected Erasure format. For example if a user is
    // trying to pool FS backend into an Erasure set.
    checkFormatErasureValues(&formatConfigs, storageDisks, setDriveCount)?;

    // All disks report unformatted we should initialized everyone.
    if shouldInitErasureDisks(&sErrs) && firstDisk {
        logger::Info("Formatting %s pool, %v set(s), %v drives per set.",
            &[&units::ordinal(poolCount as i64), &setCount, &setDriveCount]);

        // Initialize erasure code format on disks
        let format = initFormatErasure(&GlobalContext, storageDisks, setCount, setDriveCount, deploymentID, &sErrs, &deps.sys).await?;

        return Ok(format);
    }

    // Return error when quorum unformatted disks - indicating we are
    // waiting for first server to be online.
    let unformattedDisks = quorumUnformattedDisks(&sErrs);
    if unformattedDisks && !firstDisk {
        return Err(anyhow::Error::new(PeerError::NotFirstDisk));
    }

    // Return error when quorum unformatted disks but waiting for rest
    // of the servers to be online.
    if unformattedDisks && firstDisk {
        return Err(anyhow::Error::new(PeerError::FirstDiskWait));
    }

    let format = match getFormatErasureInQuorum(&formatConfigs) {
        Err(err) => {
            let mut drivesNotFound = 0;
            for format in formatConfigs.iter() {
                if format.is_some() {
                    continue;
                }
                drivesNotFound += 1;
            }
            // fmt.Errorf("%w (offline-drives=%d/%d)", err, ...): `err` (ErasureError::ReadQuorum ...) must stay in the chain, or
            // waitForFormatErasure / configRetriableErrors treat a node that starts before its peers as FATAL instead of
            // waiting (seen in the 4 node mixed run: Rust node started while 3 peers were still booting, exit 1).
            let msg = format!("{} (offline-drives={}/{})", err, drivesNotFound, formatConfigs.len());
            return Err(err.context(msg));
        }
        Ok(f) => f,
    };

    if format.ID == "" {
        return Err(anyhow!("deployment ID missing from disk format, unable to start the server"));
    }

    Ok(format)
}

// Format disks before initialization of object layer.
pub async fn waitForFormatErasure(deps: &ObjectLayerDeps, pool: &FormatPool<'_>) -> Result<(Vec<Option<Arc<dyn StorageAPI>>>, formatErasureV3)> {
    let FormatPool { endpoints, setCount, setDriveCount, .. } = *pool;
    let host = deps.engine.as_ref();
    if endpoints.len() == 0 || setCount == 0 || setDriveCount == 0 {
        return Err(anyhow::Error::new(RequestError::InvalidArgument));
    }

    // prepare getElapsedTime() to calculate elapsed time since we started trying formatting disks.
    // All times are rounded to avoid showing milli, micro and nano seconds
    let formatStartTime = std::time::Instant::now();
    let getElapsedTime = || -> String {
        // time.Now().Round(time.Second).Sub(formatStartTime).String()
        let secs = formatStartTime.elapsed().as_secs_f64().round() as u64;
        format!("{}s", secs)
    };

    let mut tries: i32 = 0;
    let mut verbose: bool = false;

    // Initialize all storage disks
    let (storageDisks, errs) = initStorageDisksWithErrors(endpoints, storageOpts { cleanUp: true, healthCheck: true }, host).await;

    if let Some(e) = checkDiskFatalErrs(&errs) {
        return Err(e);
    }

    // defer func() { if err == nil && format != nil { ... } }()
    let res: Result<formatErasureV3> = async {
        let mut format = connectLoadInitFormats(deps, false, &storageDisks, pool).await;
        if let Ok(f) = format {
            return Ok(f);
        }
        let mut err = format.err().unwrap();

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

            match connectLoadInitFormats(deps, verbose, &storageDisks, pool).await {
                Ok(f) => return Ok(f),
                Err(e) => {
                    err = e;
                }
            }

            tries += 1;
            if s3lite_errkit::has(&err, &PeerError::NotFirstDisk) {
                // Fresh setup, wait for first server to be up.
                logger::Info("Waiting for the first server to format the drives (elapsed %s)\n", &[&getElapsedTime()]);
            } else if s3lite_errkit::has(&err, &PeerError::FirstDiskWait) {
                // Fresh setup, wait for other servers to come up.
                logger::Info("Waiting for all other servers to be online to format the drives (elapses %s)\n", &[&getElapsedTime()]);
            } else if s3lite_errkit::has(&err, &ErasureError::ReadQuorum) {
                // no quorum available continue to wait for minimum number of servers.
                logger::Info("Waiting for a minimum of %d drives to come online (elapsed %s)\n",
                    &[&(endpoints.len() / 2), &getElapsedTime()]);
            } else if s3lite_errkit::has(&err, &ErasureError::WriteQuorum) {
                // no quorum available continue to wait for minimum number of servers.
                logger::Info("Waiting for a minimum of %d drives to come online (elapsed %s)\n",
                    &[&((endpoints.len() / 2) + 1), &getElapsedTime()]);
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
            deps.rt.deployment_id_ptr.store(Some(Arc::new(format.ID.clone())));

            // Set the deployment ID here to avoid races.
            xhttp::SetDeploymentID(&format.ID);
            xhttp::SetSrvVersion(Version);
            Ok((storageDisks, format))
        }
        Err(err) => Err(err),
    }
}

// Format initialisation failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum FormatInitError {
    /// Following error message is added to fix a regression in release
    /// RELEASE.2018-03-16T22-52-12Z after migrating v1 to v2 to v3. This
    /// migration failed to capture '.This' field properly which indicates
    /// the disk UUID association. Below error message is returned when
    /// we see this situation in format.json, for more info refer
    /// upstream issue 5667
    #[error("Erasure format version 3 has This field empty")]
    ErasureV3ThisEmpty,
}
