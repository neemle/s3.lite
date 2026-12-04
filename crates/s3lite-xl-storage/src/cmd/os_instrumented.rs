//! The OS calls of the drive, counted and timed per kind of call, and published to the OS trace while somebody listens.
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::cmd::os_rename_linux::rename_sys;
use crate::cmd::os_unix::access;
use crate::cmd::xl_storage_disk_id_check::LockedLastMinuteLatency;
use crate::cmd::xl_storage_noatime_supported::WRITE_MODE;
use s3lite_sysio::fsmode::FileMode;
use crate::prelude::Result;
use std::collections::HashMap;
use std::time::Duration;
use std::sync::atomic::{AtomicU64, Ordering};
use s3lite_sysio::fsops::{self, oflag};
use crate::admin_types;
use crate::internal::disk;
use crate::host::{OsCall, XlStorageHost};

/// Declares the OS calls that are counted and timed: the enum and the table of their names (the variant name is the
/// name shown in the metrics and the traces), so that a metric and its name cannot drift apart.
macro_rules! os_metrics {
    ($($variant:ident),+ $(,)?) => {
        #[derive(Clone, Copy, Debug)]
        pub(crate) enum OsMetric { $($variant),+ }

        /// The names of the metrics, in the order of [`OsMetric`].
        const OS_METRIC_NAMES: &[&str] = &[$(stringify!($variant)),+];
    };
}

os_metrics!(
    RemoveAll, Mkdir, Rename, OpenFileW, OpenFileR, Open, OpenFileDirectIO, Lstat, Remove, Stat, Access, Fdatasync, Sync,
);

impl OsMetric {
    fn name(self) -> &'static str {
        OS_METRIC_NAMES[self as usize]
    }
}

/// The counters and the latencies of the OS calls of the drives of one server.
pub struct OsMetrics {
    operations: [AtomicU64; OS_METRIC_NAMES.len()],
    latency: [LockedLastMinuteLatency; OS_METRIC_NAMES.len()],
}

impl Default for OsMetrics {
    fn default() -> Self {
        OsMetrics {
            operations: std::array::from_fn(|_| AtomicU64::new(0)),
            latency: std::array::from_fn(|_| LockedLastMinuteLatency::default()),
        }
    }
}

impl OsMetrics {
    /// Runs an OS call and counts it with the time it took (returned as well).
    pub(crate) fn measure<T>(&self, metric: OsMetric, call: impl FnOnce() -> T) -> (T, Duration) {
        let start_time = std::time::Instant::now();
        let result = call();
        let duration = start_time.elapsed();
        self.operations[metric as usize].fetch_add(1, Ordering::SeqCst);
        self.latency[metric as usize].add(duration);
        (result, duration)
    }

    /// report returns all os metrics.
    pub fn report(&self) -> admin_types::OSMetrics {
        let mut metrics = admin_types::OSMetrics::default();
        metrics.collected_at = Timestamp::now();

        let life_time_ops: HashMap<String, u64> = OS_METRIC_NAMES.iter()
            .zip(&self.operations)
            .map(|(name, operations)| (name.to_string(), operations.load(Ordering::SeqCst)))
            .filter(|(_, operations)| *operations > 0)
            .collect();
        metrics.life_time_ops = Some(life_time_ops).filter(|operations| !operations.is_empty());

        let last_minute: HashMap<String, _> = OS_METRIC_NAMES.iter()
            .zip(&self.latency)
            .map(|(name, latency)| (name.to_string(), latency.total()))
            .filter(|(_, total)| total.n > 0)
            .map(|(name, total)| (name, total.as_timed_action()))
            .collect();
        metrics.last_minute.operations = Some(last_minute).filter(|operations| !operations.is_empty());

        metrics
    }
}

/// Runs an OS call of the drive of `host`, counted and timed. With somebody listening on the OS trace the call is
/// published as well.
fn timed<T>(host: &dyn XlStorageHost, metric: OsMetric, paths: &[&str], call: impl FnOnce() -> T) -> T {
    let start_time = Timestamp::now();
    let (result, duration) = host.os_metrics().measure(metric, call);
    if host.trace().num_subscribers(admin_types::TRACE_OS) > 0 {
        host.trace().publish(admin_types::TraceInfo {
            trace_type: admin_types::TRACE_OS,
            time: start_time,
            node_name: host.local_node_name(),
            func_name: "os.".to_string() + metric.name(),
            duration,
            path: paths.join(" -> "),
            ..Default::default()
        });
    }
    result
}

/// The error the host makes the OS answer for `call` on `path` (the fault seam of [`XlStorageHost::os_fault`]; a
/// server never injects one, so the call goes on).
pub(crate) fn fault(host: &dyn XlStorageHost, call: OsCall, path: &str) -> Result<()> {
    host.os_fault(call, path).map_or(Ok(()), |error| Err(error.into()))
}

// RemoveAll captures time taken to call the underlying os.RemoveAll
pub fn remove_all(host: &dyn XlStorageHost, dir_path: &str) -> Result<()> {
    timed(host, OsMetric::RemoveAll, &[dir_path], || fsops::remove_all(dir_path).map_err(Into::into))
}

// Mkdir captures time taken to call os.Mkdir
pub fn mkdir(host: &dyn XlStorageHost, dir_path: &str, mode: FileMode) -> Result<()> {
    timed(host, OsMetric::Mkdir, &[dir_path], || {
        fault(host, OsCall::Mkdir, dir_path)?;
        fsops::mkdir(dir_path, mode.0).map_err(Into::into)
    })
}

// Rename captures time taken to call os.Rename
pub fn rename(host: &dyn XlStorageHost, source: &str, destination: &str) -> Result<()> {
    timed(host, OsMetric::Rename, &[source, destination], || {
        fault(host, OsCall::Rename, source)?;
        rename_sys(source, destination)
    })
}

// OpenFile captures time taken to call os.OpenFile
pub fn open_file(host: &dyn XlStorageHost, name: &str, flag: i32, perm: FileMode) -> Result<std::fs::File> {
    let metric = if flag & WRITE_MODE == WRITE_MODE { OsMetric::OpenFileW } else { OsMetric::OpenFileR };
    timed(host, metric, &[name], || fsops::open_file(name, flag, perm.0).map_err(Into::into))
}

// Access captures time taken to call syscall.Access()
pub fn check_access(host: &dyn XlStorageHost, name: &str) -> Result<()> {
    timed(host, OsMetric::Access, &[name], || access(name))
}

// Open captures time taken to call os.Open
pub fn open(host: &dyn XlStorageHost, name: &str) -> Result<std::fs::File> {
    timed(host, OsMetric::Open, &[name], || fsops::open_file(name, oflag::RDONLY, 0).map_err(Into::into))
}

// OpenFileDirectIO captures time taken to call disk.OpenFileDirectIO
pub fn open_file_direct_io(host: &dyn XlStorageHost, name: &str, flag: i32, perm: FileMode) -> Result<std::fs::File> {
    timed(host, OsMetric::OpenFileDirectIO, &[name], || disk::open_file_direct_io(name, flag, perm.0))
}

// modTime is the modification time of a stat result (the zero time where the platform has none).
pub(crate) fn mod_time(md: &std::fs::Metadata) -> Timestamp {
    md.modified().map(Timestamp::from).unwrap_or_default()
}

// Lstat captures time taken to call os.Lstat
pub fn lstat(host: &dyn XlStorageHost, name: &str) -> Result<std::fs::Metadata> {
    timed(host, OsMetric::Lstat, &[name], || std::fs::symlink_metadata(name).map_err(Into::into))
}

// Remove captures time taken to call os.Remove
pub fn remove_entries(host: &dyn XlStorageHost, delete_path: &str) -> Result<()> {
    timed(host, OsMetric::Remove, &[delete_path], || {
        fault(host, OsCall::Remove, delete_path)?;
        fsops::remove(delete_path).map_err(Into::into)
    })
}

// Stat captures time taken to call os.Stat
pub fn fetch_stat(host: &dyn XlStorageHost, name: &str) -> Result<std::fs::Metadata> {
    timed(host, OsMetric::Stat, &[name], || std::fs::metadata(name).map_err(Into::into))
}

// Fdatasync captures time taken to call Fdatasync
pub fn fdatasync(host: &dyn XlStorageHost, file: &std::fs::File, name: &str) -> Result<()> {
    timed(host, OsMetric::Fdatasync, &[name], || {
        fault(host, OsCall::Fdatasync, name)?;
        disk::fdatasync(file)
    })
}

// Fstat is the stat of an opened file, `name` being the path it was opened by.
pub(crate) fn file_metadata(host: &dyn XlStorageHost, file: &std::fs::File, name: &str) -> Result<std::fs::Metadata> {
    fault(host, OsCall::Fstat, name)?;
    file.metadata().map_err(Into::into)
}

// Dup is the second descriptor of an opened file, `name` being the path it was opened by.
pub(crate) fn duplicate(host: &dyn XlStorageHost, file: &std::fs::File, name: &str) -> Result<std::fs::File> {
    fault(host, OsCall::Dup, name)?;
    file.try_clone().map_err(Into::into)
}
