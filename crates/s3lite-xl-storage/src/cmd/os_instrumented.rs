//! PORT OF go-src/cmd/os-instrumented.go (237 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering};
use s3lite_sysio::fsops::{self, oflag};
use crate::admin_types;
use crate::internal::disk;
use crate::host::XlStorageHost;

//go:generate stringer -type=osMetric -trimprefix=osMetric $GOFILE

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct OsMetric(pub u8);

pub(crate) const OS_METRIC_REMOVE_ALL: OsMetric = OsMetric(0);
pub const OS_METRIC_MKDIR_ALL: OsMetric = OsMetric(1);
pub(crate) const OS_METRIC_MKDIR: OsMetric = OsMetric(2);
pub(crate) const OS_METRIC_RENAME: OsMetric = OsMetric(3);
pub(crate) const OS_METRIC_OPEN_FILE_W: OsMetric = OsMetric(4);
pub(crate) const OS_METRIC_OPEN_FILE_R: OsMetric = OsMetric(5);
pub(crate) const OS_METRIC_OPEN_FILE_W_FD: OsMetric = OsMetric(6);
pub(crate) const OS_METRIC_OPEN_FILE_R_FD: OsMetric = OsMetric(7);
pub(crate) const OS_METRIC_OPEN: OsMetric = OsMetric(8);
pub(crate) const OS_METRIC_OPEN_FILE_DIRECT_IO: OsMetric = OsMetric(9);
pub(crate) const OS_METRIC_LSTAT: OsMetric = OsMetric(10);
pub(crate) const OS_METRIC_REMOVE: OsMetric = OsMetric(11);
pub(crate) const OS_METRIC_STAT: OsMetric = OsMetric(12);
pub const OS_METRIC_ACCESS: OsMetric = OsMetric(13);
pub(crate) const OS_METRIC_CREATE: OsMetric = OsMetric(14);
pub(crate) const OS_METRIC_READ_DIRENT: OsMetric = OsMetric(15);
pub(crate) const OS_METRIC_FDATASYNC: OsMetric = OsMetric(16);
pub(crate) const OS_METRIC_SYNC: OsMetric = OsMetric(17);

// .... add more

pub(crate) const OS_METRIC_LAST: OsMetric = OsMetric(18);

pub fn init() {
    // Inject metrics.
    // TODO(port): ioutilx.OsOpenFile = OpenFile
    // TODO(port): ioutilx hooks are plain fns in the Rust port (no override); instrumented variants not injected.
    // ioutilx::OsOpenFile.set(OpenFile);
    // TODO(port): ioutilx.OpenFileDirectIO = OpenFileDirectIO
    // ioutilx::OpenFileDirectIO.set(OpenFileDirectIO);
    // TODO(port): ioutilx.OsOpen = Open
    // ioutilx::OsOpen.set(Open);
}

pub struct OsMetrics {
    // All fields must be accessed atomically and aligned.
    pub operations: [AtomicU64; 18],
    pub latency: [LockedLastMinuteLatency; 18],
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
    // time an os action.
    pub fn time(&self, metric: OsMetric) -> Box<dyn FnOnce() + Send + '_> {
        let start_time = Timestamp::now();
        Box::new(move || {
            let duration = start_time.elapsed();

            self.operations[metric.0 as usize].fetch_add(1, Ordering::SeqCst);
            self.latency[metric.0 as usize].add(duration);
        })
    }

    // incTime will increment time on metric s with a specific duration.
    pub fn inc_time(&self, metric: OsMetric, duration: Duration) {
        self.operations[metric.0 as usize].fetch_add(1, Ordering::SeqCst);
        self.latency[metric.0 as usize].add(duration);
    }
}

pub(crate) fn os_trace(metric: OsMetric, start_time: Timestamp, duration: Duration, path: &str, err: Option<&Error>) -> admin_types::TraceInfo {
    let mut err_str = String::new();
    if let Some(err) = err {
        err_str = err.to_string();
    }
    admin_types::TraceInfo {
        trace_type: admin_types::TRACE_OS,
        time: start_time,
        node_name: String::new(),
        func_name: "os.".to_string() + &metric.string(),
        duration: duration,
        path: path.to_string(),
        error: err_str,
        ..Default::default()
    }
}

/// What a finished OS call reports: the closure returned by [`updateOSMetrics`], called with the call's error.
pub(crate) type OsCallDone<'a> = Box<dyn FnOnce(Option<&Error>) + Send + 'a>;

/// Starts timing an OS call of the drive of `host`; call the result when the call is done. With nobody listening on the
/// OS trace only the counters are updated, otherwise a trace event is published as well.
pub(crate) fn update_os_metrics<'a>(host: &'a dyn XlStorageHost, metric: OsMetric, paths: &[&str]) -> OsCallDone<'a> {
    if host.trace().num_subscribers(admin_types::TRACE_OS) == 0 {
        let os_action = host.os_metrics().time(metric);
        return Box::new(move |_err: Option<&Error>| os_action());
    }

    let start_time = Timestamp::now();
    let paths: Vec<String> = paths.iter().map(std::string::ToString::to_string).collect();
    Box::new(move |err: Option<&Error>| {
        let duration = start_time.elapsed();
        host.os_metrics().inc_time(metric, duration);
        let mut ti = os_trace(metric, start_time, duration, &paths.join(" -> "), err);
        ti.node_name = host.local_node_name();
        host.trace().publish(ti);
    })
}

// NOTE: Go's `defer updateOSMetrics(..)(err)` evaluates `err` when the defer statement runs
// (always nil), so the deferred calls below pass None, 1:1.

// RemoveAll captures time taken to call the underlying os.RemoveAll
pub fn remove_all(host: &dyn XlStorageHost, dir_path: &str) -> Result<()> {
    let _defer = scopeguard::guard(update_os_metrics(host, OS_METRIC_REMOVE_ALL, &[dir_path]), |f| f(None));
    fsops::remove_all(dir_path).map_err(Into::into)
}

// Mkdir captures time taken to call os.Mkdir
pub fn mkdir(host: &dyn XlStorageHost, dir_path: &str, mode: FileMode) -> Result<()> {
    let _defer = scopeguard::guard(update_os_metrics(host, OS_METRIC_MKDIR, &[dir_path]), |f| f(None));
    fsops::mkdir(dir_path, mode.0).map_err(Into::into)
}

// MkdirAll captures time taken to call os.MkdirAll
pub fn mkdir_all(host: &dyn XlStorageHost, dir_path: &str, mode: FileMode, base_dir: &str) -> Result<()> {
    let _defer = scopeguard::guard(update_os_metrics(host, OS_METRIC_MKDIR_ALL, &[dir_path]), |f| f(None));
    os_mkdir_all(host, dir_path, mode, base_dir)
}

// Rename captures time taken to call os.Rename
pub fn rename(host: &dyn XlStorageHost, source: &str, destination: &str) -> Result<()> {
    let _defer = scopeguard::guard(update_os_metrics(host, OS_METRIC_RENAME, &[source, destination]), |f| f(None));
    rename_sys(source, destination)
}

// OpenFile captures time taken to call os.OpenFile
pub fn open_file(host: &dyn XlStorageHost, name: &str, flag: i32, perm: FileMode) -> Result<std::fs::File> {
    let metric = if flag & WRITE_MODE == WRITE_MODE { OS_METRIC_OPEN_FILE_W } else { OS_METRIC_OPEN_FILE_R };
    let _defer = scopeguard::guard(update_os_metrics(host, metric, &[name]), |f| f(None));
    fsops::open_file(name, flag, perm.0).map_err(Into::into)
}

// Access captures time taken to call syscall.Access()
pub fn check_access(host: &dyn XlStorageHost, name: &str) -> Result<()> {
    let _defer = scopeguard::guard(update_os_metrics(host, OS_METRIC_ACCESS, &[name]), |f| f(None));
    access(host, name)
}

// Open captures time taken to call os.Open
pub fn open(host: &dyn XlStorageHost, name: &str) -> Result<std::fs::File> {
    let _defer = scopeguard::guard(update_os_metrics(host, OS_METRIC_OPEN, &[name]), |f| f(None));
    fsops::open_file(name, oflag::RDONLY, 0).map_err(Into::into)
}

// OpenFileDirectIO captures time taken to call disk.OpenFileDirectIO
pub fn open_file_direct_io(host: &dyn XlStorageHost, name: &str, flag: i32, perm: FileMode) -> Result<std::fs::File> {
    let _defer = scopeguard::guard(update_os_metrics(host, OS_METRIC_OPEN_FILE_DIRECT_IO, &[name]), |f| f(None));
    disk::open_file_direct_io(name, flag, perm.0)
}

// modTime is the modification time of a stat result (the zero time where the platform has none).
pub fn mod_time(md: &std::fs::Metadata) -> Timestamp {
    md.modified().map(Timestamp::from).unwrap_or_default()
}

// Lstat captures time taken to call os.Lstat
pub fn lstat(host: &dyn XlStorageHost, name: &str) -> Result<std::fs::Metadata> {
    let _defer = scopeguard::guard(update_os_metrics(host, OS_METRIC_LSTAT, &[name]), |f| f(None));
    std::fs::symlink_metadata(name).map_err(Into::into)
}

// Remove captures time taken to call os.Remove
pub fn remove_entries(host: &dyn XlStorageHost, delete_path: &str) -> Result<()> {
    let _defer = scopeguard::guard(update_os_metrics(host, OS_METRIC_REMOVE, &[delete_path]), |f| f(None));
    fsops::remove(delete_path).map_err(Into::into)
}

// Stat captures time taken to call os.Stat
pub fn fetch_stat(host: &dyn XlStorageHost, name: &str) -> Result<std::fs::Metadata> {
    let _defer = scopeguard::guard(update_os_metrics(host, OS_METRIC_STAT, &[name]), |f| f(None));
    std::fs::metadata(name).map_err(Into::into)
}

// Create captures time taken to call os.Create
pub fn create(host: &dyn XlStorageHost, name: &str) -> Result<std::fs::File> {
    let _defer = scopeguard::guard(update_os_metrics(host, OS_METRIC_CREATE, &[name]), |f| f(None));
    fsops::open_file(name, oflag::RDWR | oflag::CREATE | oflag::TRUNC, 0o666).map_err(Into::into)
}

// Fdatasync captures time taken to call Fdatasync
pub fn fdatasync(host: &dyn XlStorageHost, f: &std::fs::File, name: &str) -> Result<()> {
    let _defer = scopeguard::guard(update_os_metrics(host, OS_METRIC_FDATASYNC, &[name]), |f| f(None));
    disk::fdatasync(f)
}

impl OsMetrics {
    // report returns all os metrics.
    pub fn report(&self) -> admin_types::OSMetrics {
        let mut metrics = admin_types::OSMetrics::default();
        metrics.collected_at = Timestamp::now();
        metrics.life_time_ops = Some(HashMap::with_capacity(OS_METRIC_LAST.0 as usize));
        for i in 0..OS_METRIC_LAST.0 {
            let i = OsMetric(i);
            let n = self.operations[i.0 as usize].load(Ordering::SeqCst);
            if n > 0 {
                metrics.life_time_ops.as_mut().unwrap().insert(i.string(), n);
            }
        }
        if metrics.life_time_ops.as_ref().unwrap().is_empty() {
            metrics.life_time_ops = None;
        }

        metrics.last_minute.operations = Some(HashMap::with_capacity(OS_METRIC_LAST.0 as usize));
        for i in 0..OS_METRIC_LAST.0 {
            let i = OsMetric(i);
            let lm = self.latency[i.0 as usize].total();
            if lm.n > 0 {
                metrics.last_minute.operations.as_mut().unwrap().insert(i.string(), lm.as_timed_action());
            }
        }
        if metrics.last_minute.operations.as_ref().unwrap().is_empty() {
            metrics.last_minute.operations = None;
        }

        metrics
    }
}
