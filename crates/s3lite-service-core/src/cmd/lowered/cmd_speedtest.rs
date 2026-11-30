//! Items lowered out of `cmd/speedtest` so that the crates form a DAG (services split, phase A).

use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::cmd::AppState;
use s3lite_types::domain::types::FORMAT_CONFIG_FILE;
use s3lite_types::cmd::StorageError;
use crate::cmd::VERSION;
use s3lite_xl_storage::cmd::lstat;
use s3lite_ctx::Ctx;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use s3lite_auth::auth;
use s3lite_admin_types as admin_types;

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

// drivePerfWrite writes `size` bytes in `block` sized writes to `file`, syncs it and returns the bytes per second.
pub fn drive_perf_write(file: &std::path::Path, block: usize, size: u64) -> std::io::Result<u64> {
    use std::io::Write;
    let buffer = drive_perf_buffer(block, size, 0xa5)?;
    let start = std::time::Instant::now();
    let mut output = std::fs::File::create(file)?;
    let mut written: u64 = 0;
    while written < size {
        let chunk = std::cmp::min(block as u64, size - written) as usize;
        output.write_all(&buffer[..chunk])?;
        written += chunk as u64;
    }
    output.sync_all()?;
    Ok((size as f64 / start.elapsed().as_secs_f64().max(1e-9)) as u64)
}

// drivePerfRead reads `file` back in `block` sized reads and returns the bytes per second.
pub fn drive_perf_read(file: &std::path::Path, block: usize, size: u64) -> std::io::Result<u64> {
    use std::io::Read;
    let mut buffer = drive_perf_buffer(block, size, 0)?;
    let start = std::time::Instant::now();
    let mut input = std::fs::File::open(file)?;
    while input.read(&mut buffer)? != 0 {}
    Ok((size as f64 / start.elapsed().as_secs_f64().max(1e-9)) as u64)
}

fn drive_perf_buffer(block: usize, size: u64, fill: u8) -> std::io::Result<Vec<u8>> {
    let length = size.min(block as u64) as usize;
    let mut buffer = Vec::new();
    buffer.try_reserve_exact(length).map_err(std::io::Error::other)?;
    buffer.resize(length, fill);
    Ok(buffer)
}

// drivePerfOne benchmarks one drive: a temporary file below `dir` is written, read back and removed.
pub fn drive_perf_one(path: String, directory: String, block: usize, size: u64) -> admin_types::DrivePerf {
    let file = std::path::Path::new(&directory).join(format!("dperf-{}", uuid::Uuid::new_v4()));
    let outcome = drive_perf_write(&file, block, size).and_then(|write_throughput| drive_perf_read(&file, block, size).map(|read_throughput| (write_throughput, read_throughput)));
    let _ = std::fs::remove_file(&file);
    let mut result = admin_types::DrivePerf { path, ..Default::default() };
    match outcome {
        Ok((write_throughput, read_throughput)) => {
            result.write_throughput = write_throughput;
            result.read_throughput = read_throughput;
        }
        Err(error) => result.error = error.to_string(),
    }
    result
}

// drivePerfRun benchmarks the (drive path, temp dir) pairs, one after the other when opts.Serial is set; the
// results keep the input order. The string is the run error ("" when there is none).
pub async fn drive_perf_run(ctx: &CancellationToken, drives: Vec<(String, String)>, options: &admin_types::DriveSpeedTestOpts) -> (Vec<admin_types::DrivePerf>, String) {
    drive_perf_run_with(ctx, drives, options, |path, directory, block, size| {
        tokio::task::spawn_blocking(move || drive_perf_one(path, directory, block, size))
    }).await
}

async fn drive_perf_run_with(
    ctx: &CancellationToken,
    drives: Vec<(String, String)>,
    options: &admin_types::DriveSpeedTestOpts,
    worker: fn(String, String, usize, u64) -> tokio::task::JoinHandle<admin_types::DrivePerf>,
) -> (Vec<admin_types::DrivePerf>, String) {
    let block_size = if options.block_size == 0 { 4 << 20 } else { options.block_size };
    if block_size > isize::MAX as u64 {
        return (Vec::new(), "drive benchmark block size exceeds the supported maximum".to_owned());
    }
    let block = block_size as usize;
    let size = if options.file_size == 0 { 1 << 30 } else { options.file_size };
    let mut results = Vec::with_capacity(drives.len());
    let mut pending = Vec::with_capacity(drives.len());
    for (path, directory) in drives {
        if ctx.is_cancelled() {
            return (results, "context canceled".to_string());
        }
        let task = worker(path, directory, block, size);
        if !options.serial {
            pending.push(task);
        } else if let Some(error) = collect_drive_perf(vec![task], &mut results).await {
            return (results, error);
        }
    }
    if let Some(error) = collect_drive_perf(pending, &mut results).await {
        return (results, error);
    }
    (results, if ctx.is_cancelled() { "context canceled".to_string() } else { String::new() })
}

/// Waits for the benchmarks one after the other and keeps what they measured; the error of the first one that failed.
pub async fn collect_drive_perf(tasks: Vec<tokio::task::JoinHandle<admin_types::DrivePerf>>, results: &mut Vec<admin_types::DrivePerf>) -> Option<String> {
    for task in tasks {
        match task.await {
            Ok(perf) => results.push(perf),
            Err(error) => return Some(error.to_string()),
        }
    }
    None
}

/// The local drives to benchmark with their temporary directory (only formatted drives are benchmarked), and the paths of
/// the drives that are not formatted.
pub fn formatted_drives(app: &AppState) -> (Vec<(String, String)>, Vec<String>) {
    let sys = app.host_ports().node.sys_dirs();
    let storage_host = s3lite_xl_storage::host::DefaultXlStorageHost::new();
    let local_paths = app.host_ports().node.endpoints().local_disks_paths();
    let (formatted, ignored): (Vec<String>, Vec<String>) =
        local_paths.iter().cloned().partition(|path| lstat(&storage_host, &path_join(&[path.as_str(), sys.meta(), FORMAT_CONFIG_FILE])).is_ok());
    let drives = formatted
        .into_iter()
        .map(|path| {
            let temporary = path_join(&[path.as_str(), sys.tmp()]);
            (path, temporary)
        })
        .collect();
    (drives, ignored)
}

pub async fn drive_speed_test(app: &AppState, ctx: &Ctx, options: admin_types::DriveSpeedTestOpts) -> admin_types::DriveSpeedTestResult {
    let host = app.host_ports();
    let ctx: CancellationToken = ctx.to_token();
    let (drives, ignored_paths) = formatted_drives(app);

    let scheme = ["http", "https"][usize::from(host.node.is_tls())];
    // Go: (&url.URL{Scheme: scheme, Host: globalLocalNodeName}).String() -- no path, so no trailing slash
    let endpoint = format!("{}://{}", scheme, host.node.local_node_name());

    let (mut results, error) = drive_perf_run(&ctx, drives, &options).await;
    for ignored in ignored_paths {
        results.push(admin_types::DrivePerf { path: ignored, error: StorageError::FaultyDisk.to_string(), ..Default::default() });
    }
    admin_types::DriveSpeedTestResult { endpoint, version: VERSION.to_string(), drive_perf: results, error }
}

#[cfg(test)]
#[path = "cmd_speedtest_tests.rs"]
mod cmd_speedtest_tests;
