//! PORT OF go-src/cmd/speedtest.go (308 lines)
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use super::*;

use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::internal::auth;
use crate::admin_types;

pub const SPEED_TEST: &str = "speedtest";

#[derive(Clone, Default)]
pub struct SpeedTestOpts {
    pub object_size: isize,
    pub concurrency_start: isize,
    pub concurrency: isize,
    pub duration: Duration,
    pub autotune: bool,
    pub storage_class: String,
    pub bucket_name: String,
    pub enable_sha256: bool,
    pub enable_multipart: bool,
    pub creds: auth::Credentials,
}

// Get the max throughput and iops numbers.
pub fn object_speed_test(app: &'static AppState, ctx: &Ctx, options: SpeedTestOpts) -> mpsc::Receiver<admin_types::SpeedTestResult> {
        let ctx: tokio_util::sync::CancellationToken = ctx.to_token();
    let (ch, receiver) = mpsc::channel::<admin_types::SpeedTestResult>(1);
    tokio::spawn(async move {
        // defer xioutil.SafeClose(ch) -- sender dropped at end of task

        let mut concurrency: isize = options.concurrency_start;

        if options.autotune {
            // if we have less drives than concurrency then choose
            // only the concurrency to be number of drives to start
            // with - since default '32' might be big and may not
            // complete in total time of 10s.
            if (app.rt.endpoints.read().n_endpoints() as isize) < concurrency {
                concurrency = app.rt.endpoints.read().n_endpoints() as isize;
            }

            // Check if we have local disks per pool less than
            // the concurrency make sure we choose only the "start"
            // concurrency to be equal to the lowest number of
            // local disks per server.
            for local_disk_count in app.rt.endpoints.read().n_local_disks_paths_per_pool() {
                let local_disk_count = local_disk_count as isize;
                if local_disk_count < concurrency {
                    concurrency = local_disk_count;
                }
            }

            // Any concurrency less than '4' just stick to '4' concurrent
            // operations for now to begin with.
            if concurrency < 4 {
                concurrency = 4;
            }

            // if GOMAXPROCS is set to a lower value then choose to use
            // concurrency == GOMAXPROCS instead.
            let gomaxprocs = std::thread::available_parallelism().map_or(1, |n| n.get() as isize);
            if gomaxprocs < concurrency {
                concurrency = gomaxprocs;
            }
        }

        let mut throughput_highest_get = 0u64;
        let mut throughput_highest_put = 0u64;
        let mut throughput_highest_results: Vec<SpeedTestResult> = Vec::new();

        macro_rules! send_result {
            () => {{
                let mut result = admin_types::SpeedTestResult::default();

                let duration_secs = options.duration.as_secs_f64();

                result.get_stats.throughput_per_sec = throughput_highest_get / (duration_secs as u64);
                result.get_stats.objects_per_sec = throughput_highest_get / (options.object_size as u64) / (duration_secs as u64);
                result.put_stats.throughput_per_sec = throughput_highest_put / (duration_secs as u64);
                result.put_stats.objects_per_sec = throughput_highest_put / (options.object_size as u64) / (duration_secs as u64);
                let mut total_upload_times = admin_types::TimeDurations::default();
                let mut total_download_times = admin_types::TimeDurations::default();
                let mut total_download_ttfb = admin_types::TimeDurations::default();
                for i in 0..throughput_highest_results.len() {
                    let mut err_str = String::new();
                    if throughput_highest_results[i].error != "" {
                        err_str = throughput_highest_results[i].error.clone();
                    }

                    // if the default concurrency yields zero results, throw an error.
                    if throughput_highest_results[i].downloads == 0 && options.concurrency_start == concurrency {
                        err_str = format!(
                            "no results for downloads upon first attempt, concurrency {} and duration {}",
                            options.concurrency_start, s3lite_time::duration_string(options.duration)
                        );
                    }

                    // if the default concurrency yields zero results, throw an error.
                    if throughput_highest_results[i].uploads == 0 && options.concurrency_start == concurrency {
                        err_str = format!(
                            "no results for uploads upon first attempt, concurrency {} and duration {}",
                            options.concurrency_start, s3lite_time::duration_string(options.duration)
                        );
                    }

                    result.put_stats.servers.push(admin_types::SpeedTestStatServer {
                        endpoint: throughput_highest_results[i].endpoint.clone(),
                        throughput_per_sec: throughput_highest_results[i].uploads / (duration_secs as u64),
                        objects_per_sec: throughput_highest_results[i].uploads / (options.object_size as u64) / (duration_secs as u64),
                        err: err_str.clone(),
                        ..Default::default()
                    });

                    result.get_stats.servers.push(admin_types::SpeedTestStatServer {
                        endpoint: throughput_highest_results[i].endpoint.clone(),
                        throughput_per_sec: throughput_highest_results[i].downloads / (duration_secs as u64),
                        objects_per_sec: throughput_highest_results[i].downloads / (options.object_size as u64) / (duration_secs as u64),
                        err: err_str.clone(),
                        ..Default::default()
                    });

                    total_upload_times.extend(throughput_highest_results[i].upload_times.iter().cloned());
                    total_download_times.extend(throughput_highest_results[i].download_times.iter().cloned());
                    total_download_ttfb.extend(throughput_highest_results[i].download_ttfb.iter().cloned());
                }

                result.put_stats.response = total_upload_times.measure();
                result.get_stats.response = total_download_times.measure();
                result.get_stats.ttfb = total_download_ttfb.measure();

                result.size = options.object_size;
                result.disks = app.rt.endpoints.read().n_endpoints();
                result.servers = (app.notify.notification_sys.peer_clients.len() + 1) as isize;
                result.version = VERSION.to_string();
                result.concurrent = concurrency;

                tokio::select! {
                    _ = ch.send(result) => {}
                    _ = ctx.cancelled() => {
                        return;
                    }
                }
            }};
        }

        loop {
            if ctx.is_cancelled() {
                // If the client got disconnected stop the speedtest.
                return;
            }

            let sopts = SpeedTestOpts {
                object_size: options.object_size,
                concurrency,
                duration: options.duration,
                storage_class: options.storage_class.clone(),
                bucket_name: options.bucket_name.clone(),
                enable_sha256: options.enable_sha256,
                enable_multipart: options.enable_multipart,
                creds: options.creds.clone(),
                ..Default::default()
            };

            let mut results = app.notify.notification_sys.speed_test(&Ctx::from(&ctx), sopts).await;
            results.sort_by(|a, b| a.endpoint.cmp(&b.endpoint));

            let mut total_put = 0u64;
            let mut total_get = 0u64;
            for result in results.iter() {
                total_put += result.uploads;
                total_get += result.downloads;
            }

            if total_get < throughput_highest_get {
                // Following check is for situations
                // when Writes() scale higher than Reads()
                // - practically speaking this never happens
                // and should never happen - however it has
                // been seen recently due to hardware issues
                // causes Reads() to go slower than Writes().
                //
                // Send such results anyways as this shall
                // expose a problem underneath.
                if total_put > throughput_highest_put {
                    throughput_highest_results = results.clone();
                    throughput_highest_put = total_put;
                    // let the client see lower value as well
                    throughput_highest_get = total_get;
                }
                send_result!();
                break;
            }

            // We break if we did not see 2.5% growth rate in total GET
            // requests, we have reached our peak at this point.
            let do_break = ((total_get.wrapping_sub(throughput_highest_get)) as f64) / (total_get as f64) < 0.025;

            throughput_highest_get = total_get;
            throughput_highest_results = results.clone();
            throughput_highest_put = total_put;

            if do_break {
                send_result!();
                break;
            }

            for result in results.iter() {
                if !result.error.is_empty() {
                    // Break out on errors.
                    send_result!();
                    return;
                }
            }

            send_result!();
            if !options.autotune {
                break;
            }

            // Try with a higher concurrency to see if we get better throughput
            concurrency += (concurrency + 1) / 2;
        }
    });
    receiver
}

// drivePerfWrite writes `size` bytes in `block` sized writes to `file`, syncs it and returns the bytes per second.
fn drive_perf_write(file: &std::path::Path, block: usize, size: u64) -> std::io::Result<u64> {
    use std::io::Write;
    let buffer = vec![0xa5u8; block];
    let start = std::time::Instant::now();
    let mut f = std::fs::File::create(file)?;
    let mut written: u64 = 0;
    while written < size {
        let n = std::cmp::min(block as u64, size - written) as usize;
        f.write_all(&buffer[..n])?;
        written += n as u64;
    }
    f.sync_all()?;
    Ok((size as f64 / start.elapsed().as_secs_f64().max(1e-9)) as u64)
}

// drivePerfRead reads `file` back in `block` sized reads and returns the bytes per second.
fn drive_perf_read(file: &std::path::Path, block: usize, size: u64) -> std::io::Result<u64> {
    use std::io::Read;
    let mut buffer = vec![0u8; block];
    let start = std::time::Instant::now();
    let mut f = std::fs::File::open(file)?;
    while f.read(&mut buffer)? != 0 {}
    Ok((size as f64 / start.elapsed().as_secs_f64().max(1e-9)) as u64)
}

// drivePerfOne benchmarks one drive: a temporary file below `dir` is written, read back and removed.
fn drive_perf_one(path: String, directory: String, block: usize, size: u64) -> admin_types::DrivePerf {
    let file = std::path::Path::new(&directory).join(format!("dperf-{}", uuid::Uuid::new_v4()));
    let outcome = drive_perf_write(&file, block, size).and_then(|w| drive_perf_read(&file, block, size).map(|r| (w, r)));
    let _ = std::fs::remove_file(&file);
    let mut res = admin_types::DrivePerf { path: path, ..Default::default() };
    match outcome {
        Ok((w, r)) => {
            res.write_throughput = w;
            res.read_throughput = r;
        }
        Err(e) => res.error = e.to_string(),
    }
    res
}

// drivePerfRun benchmarks the (drive path, temp dir) pairs, one after the other when opts.Serial is set; the
// results keep the input order. The string is the run error ("" when there is none).
async fn drive_perf_run(ctx: &CancellationToken, drives: Vec<(String, String)>, options: &admin_types::DriveSpeedTestOpts) -> (Vec<admin_types::DrivePerf>, String) {
    let block = (if options.block_size == 0 { 4 << 20 } else { options.block_size }) as usize;
    let size = if options.file_size == 0 { 1 << 30 } else { options.file_size };
    let mut results = Vec::with_capacity(drives.len());
    let mut pending = Vec::with_capacity(drives.len());
    for (path, directory) in drives {
        if ctx.is_cancelled() {
            return (results, "context canceled".to_string());
        }
        let task = tokio::task::spawn_blocking(move || drive_perf_one(path, directory, block, size));
        if !options.serial {
            pending.push(task);
            continue;
        }
        match task.await {
            Ok(r) => results.push(r),
            Err(e) => return (results, e.to_string()),
        }
    }
    for task in pending {
        match task.await {
            Ok(r) => results.push(r),
            Err(e) => return (results, e.to_string()),
        }
    }
    (results, if ctx.is_cancelled() { "context canceled".to_string() } else { String::new() })
}

pub async fn drive_speed_test(app: &AppState, ctx: &Ctx, options: admin_types::DriveSpeedTestOpts) -> admin_types::DriveSpeedTestResult {
    let ctx: CancellationToken = ctx.to_token();
    let mut drives: Vec<(String, String)> = Vec::new();
    let mut ignored_paths: Vec<String> = Vec::new();
    let sys = app.rt.sys_dirs();
    for lp in app.rt.endpoints.read().local_disks_paths().iter() {
        if lstat(&s3lite_xl_storage::host::DefaultXlStorageHost::new(), &path_join(&[lp.as_str(), sys.meta(), FORMAT_CONFIG_FILE])).is_ok() {
            drives.push((lp.clone(), path_join(&[lp.as_str(), sys.tmp()])));
        } else {
            // Benchmark only formatted drives.
            ignored_paths.push(lp.clone());
        }
    }

    let scheme = if app.rt.is_tls.load(std::sync::atomic::Ordering::SeqCst) { "https" } else { "http" };
    // Go: (&url.URL{Scheme: scheme, Host: globalLocalNodeName}).String() -- no path, so no trailing slash
    let endpoint = format!("{}://{}", scheme, app.rt.local_node_name.read());

    let (mut results, err) = drive_perf_run(&ctx, drives, &options).await;
    for inp in ignored_paths {
        results.push(admin_types::DrivePerf { path: inp, error: StorageError::FaultyDisk.to_string(), ..Default::default() });
    }
    admin_types::DriveSpeedTestResult { endpoint: endpoint, version: VERSION.to_string(), drive_perf: results, error: err }
}
