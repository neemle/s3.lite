//! PORT OF go-src/cmd/speedtest.go (308 lines)
#![warn(unused_must_use)]
use s3lite_service_core::cmd::AppState;
use s3lite_types::domain::types::FORMAT_CONFIG_FILE;
use crate::SpeedTestResult;
use s3lite_types::cmd::StorageError;
use s3lite_service_core::cmd::VERSION;
use s3lite_xl_storage::cmd::lstat;
use s3lite_ctx::Ctx;

use std::time::Duration;
use tokio::sync::mpsc;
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

/// The concurrency an autotuned run of the object speed test starts with.
fn autotuned_start_concurrency(app: &AppState, start: isize) -> isize {
    let mut concurrency = start;
    let endpoints = app.rt.endpoints.read();
    // if we have less drives than concurrency then choose
    // only the concurrency to be number of drives to start
    // with - since default '32' might be big and may not
    // complete in total time of 10s.
    concurrency = concurrency.min(endpoints.n_endpoints() as isize);

    // Check if we have local disks per pool less than
    // the concurrency make sure we choose only the "start"
    // concurrency to be equal to the lowest number of
    // local disks per server.
    for local_disk_count in endpoints.n_local_disks_paths_per_pool() {
        concurrency = concurrency.min(local_disk_count as isize);
    }

    // Any concurrency less than '4' just stick to '4' concurrent
    // operations for now to begin with.
    concurrency = concurrency.max(4);

    // if GOMAXPROCS is set to a lower value then choose to use
    // concurrency == GOMAXPROCS instead.
    let gomaxprocs = std::thread::available_parallelism().map_or(1, |parallelism| parallelism.get() as isize);
    concurrency.min(gomaxprocs)
}

/// One run of the object speed test: the concurrency is raised while the throughput grows, the best results are reported.
struct ObjectSpeedTest {
    app: &'static AppState,
    options: SpeedTestOpts,
    ctx: CancellationToken,
    sender: mpsc::Sender<admin_types::SpeedTestResult>,
    concurrency: isize,
    throughput_highest_get: u64,
    throughput_highest_put: u64,
    throughput_highest_results: Vec<SpeedTestResult>,
}

impl ObjectSpeedTest {
    fn new(app: &'static AppState, ctx: CancellationToken, options: SpeedTestOpts, sender: mpsc::Sender<admin_types::SpeedTestResult>) -> Self {
        let concurrency = if options.autotune { autotuned_start_concurrency(app, options.concurrency_start) } else { options.concurrency_start };
        Self { app, options, ctx, sender, concurrency, throughput_highest_get: 0, throughput_highest_put: 0, throughput_highest_results: Vec::new() }
    }

    /// The error of a node: its own, or that the first attempt with the default concurrency yielded nothing.
    fn node_error(&self, node: &SpeedTestResult) -> String {
        let mut error = node.error.clone();
        let first_attempt = self.options.concurrency_start == self.concurrency;
        // if the default concurrency yields zero results, throw an error.
        if node.downloads == 0 && first_attempt {
            error = format!("no results for downloads upon first attempt, concurrency {} and duration {}", self.options.concurrency_start, s3lite_time::duration_string(self.options.duration));
        }
        if node.uploads == 0 && first_attempt {
            error = format!("no results for uploads upon first attempt, concurrency {} and duration {}", self.options.concurrency_start, s3lite_time::duration_string(self.options.duration));
        }
        error
    }

    fn server_stat(&self, endpoint: &str, bytes: u64, error: &str) -> admin_types::SpeedTestStatServer {
        let duration_secs = self.options.duration.as_secs_f64() as u64;
        admin_types::SpeedTestStatServer {
            endpoint: endpoint.to_string(),
            throughput_per_sec: bytes / duration_secs,
            objects_per_sec: bytes / (self.options.object_size as u64) / duration_secs,
            err: error.to_string(),
            ..Default::default()
        }
    }

    /// The result to report from the best throughput seen so far.
    fn current_result(&self) -> admin_types::SpeedTestResult {
        let mut result = admin_types::SpeedTestResult::default();
        let duration_secs = self.options.duration.as_secs_f64() as u64;
        let object_size = self.options.object_size as u64;

        result.get_stats.throughput_per_sec = self.throughput_highest_get / duration_secs;
        result.get_stats.objects_per_sec = self.throughput_highest_get / object_size / duration_secs;
        result.put_stats.throughput_per_sec = self.throughput_highest_put / duration_secs;
        result.put_stats.objects_per_sec = self.throughput_highest_put / object_size / duration_secs;
        let mut total_upload_times = admin_types::TimeDurations::default();
        let mut total_download_times = admin_types::TimeDurations::default();
        let mut total_download_ttfb = admin_types::TimeDurations::default();
        for node in self.throughput_highest_results.iter() {
            let error = self.node_error(node);
            result.put_stats.servers.push(self.server_stat(&node.endpoint, node.uploads, &error));
            result.get_stats.servers.push(self.server_stat(&node.endpoint, node.downloads, &error));

            total_upload_times.extend(node.upload_times.iter().cloned());
            total_download_times.extend(node.download_times.iter().cloned());
            total_download_ttfb.extend(node.download_ttfb.iter().cloned());
        }

        result.put_stats.response = total_upload_times.measure();
        result.get_stats.response = total_download_times.measure();
        result.get_stats.ttfb = total_download_ttfb.measure();

        result.size = self.options.object_size;
        result.disks = self.app.rt.endpoints.read().n_endpoints();
        result.servers = (self.app.notify.notification_sys.peer_clients.len() + 1) as isize;
        result.version = VERSION.to_string();
        result.concurrent = self.concurrency;
        result
    }

    /// Sends the current result; `false` when the client went away.
    async fn report(&self) -> bool {
        tokio::select! {
            _ = self.sender.send(self.current_result()) => true,
            _ = self.ctx.cancelled() => false,
        }
    }

    fn node_options(&self) -> SpeedTestOpts {
        SpeedTestOpts {
            object_size: self.options.object_size,
            concurrency: self.concurrency,
            duration: self.options.duration,
            storage_class: self.options.storage_class.clone(),
            bucket_name: self.options.bucket_name.clone(),
            enable_sha256: self.options.enable_sha256,
            enable_multipart: self.options.enable_multipart,
            creds: self.options.creds.clone(),
            ..Default::default()
        }
    }

    /// Keeps the results when the writes scale higher than the reads, and lets the client see the lower read value as well.
    fn keep_higher_puts(&mut self, results: &[SpeedTestResult], total_put: u64, total_get: u64) {
        if total_put > self.throughput_highest_put {
            self.throughput_highest_results = results.to_vec();
            self.throughput_highest_put = total_put;
            self.throughput_highest_get = total_get;
        }
    }

    async fn run(mut self) {
        loop {
            if self.ctx.is_cancelled() {
                // If the client got disconnected stop the speedtest.
                return;
            }

            let mut results = self.app.notify.notification_sys.speed_test(&Ctx::from(&self.ctx), self.node_options()).await;
            results.sort_by(|left, right| left.endpoint.cmp(&right.endpoint));
            let total_put: u64 = results.iter().map(|result| result.uploads).sum();
            let total_get: u64 = results.iter().map(|result| result.downloads).sum();

            if total_get < self.throughput_highest_get {
                // Following check is for situations
                // when Writes() scale higher than Reads()
                // - practically speaking this never happens
                // and should never happen - however it has
                // been seen recently due to hardware issues
                // causes Reads() to go slower than Writes().
                //
                // Send such results anyways as this shall
                // expose a problem underneath.
                self.keep_higher_puts(&results, total_put, total_get);
                self.report().await;
                return;
            }

            // We break if we did not see 2.5% growth rate in total GET
            // requests, we have reached our peak at this point.
            let reached_peak = ((total_get.wrapping_sub(self.throughput_highest_get)) as f64) / (total_get as f64) < 0.025;

            self.throughput_highest_get = total_get;
            self.throughput_highest_put = total_put;
            // Break out on errors.
            let failed = results.iter().any(|result| !result.error.is_empty());
            self.throughput_highest_results = results;

            if !self.report().await || reached_peak || failed || !self.options.autotune {
                return;
            }

            // Try with a higher concurrency to see if we get better throughput
            self.concurrency += (self.concurrency + 1) / 2;
        }
    }
}

// Get the max throughput and iops numbers.
pub fn object_speed_test(app: &'static AppState, ctx: &Ctx, options: SpeedTestOpts) -> mpsc::Receiver<admin_types::SpeedTestResult> {
    let (sender, receiver) = mpsc::channel::<admin_types::SpeedTestResult>(1);
    // the sender is dropped when the task ends
    tokio::spawn(ObjectSpeedTest::new(app, ctx.to_token(), options, sender).run());
    receiver
}

// drivePerfWrite writes `size` bytes in `block` sized writes to `file`, syncs it and returns the bytes per second.
fn drive_perf_write(file: &std::path::Path, block: usize, size: u64) -> std::io::Result<u64> {
    use std::io::Write;
    let buffer = vec![0xa5u8; block];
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
fn drive_perf_read(file: &std::path::Path, block: usize, size: u64) -> std::io::Result<u64> {
    use std::io::Read;
    let mut buffer = vec![0u8; block];
    let start = std::time::Instant::now();
    let mut input = std::fs::File::open(file)?;
    while input.read(&mut buffer)? != 0 {}
    Ok((size as f64 / start.elapsed().as_secs_f64().max(1e-9)) as u64)
}

// drivePerfOne benchmarks one drive: a temporary file below `dir` is written, read back and removed.
fn drive_perf_one(path: String, directory: String, block: usize, size: u64) -> admin_types::DrivePerf {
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
async fn collect_drive_perf(tasks: Vec<tokio::task::JoinHandle<admin_types::DrivePerf>>, results: &mut Vec<admin_types::DrivePerf>) -> Option<String> {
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
fn formatted_drives(app: &AppState) -> (Vec<(String, String)>, Vec<String>) {
    let sys = app.rt.sys_dirs();
    let storage_host = s3lite_xl_storage::host::DefaultXlStorageHost::new();
    let local_paths = app.rt.endpoints.read().local_disks_paths();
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
    let ctx: CancellationToken = ctx.to_token();
    let (drives, ignored_paths) = formatted_drives(app);

    let scheme = if app.rt.is_tls.load(std::sync::atomic::Ordering::SeqCst) { "https" } else { "http" };
    // Go: (&url.URL{Scheme: scheme, Host: globalLocalNodeName}).String() -- no path, so no trailing slash
    let endpoint = format!("{}://{}", scheme, app.rt.local_node_name.read());

    let (mut results, error) = drive_perf_run(&ctx, drives, &options).await;
    for ignored in ignored_paths {
        results.push(admin_types::DrivePerf { path: ignored, error: StorageError::FaultyDisk.to_string(), ..Default::default() });
    }
    admin_types::DriveSpeedTestResult { endpoint, version: VERSION.to_string(), drive_perf: results, error }
}
