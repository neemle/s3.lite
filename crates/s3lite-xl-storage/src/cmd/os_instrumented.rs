//! PORT OF go-src/cmd/os-instrumented.go (237 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering};
use s3lite_sysio::fsops::{self, oflag};
use crate::madmin;
use crate::internal::disk;
use crate::internal::ioutil as ioutilx;
use crate::host::XlStorageHost;

//go:generate stringer -type=osMetric -trimprefix=osMetric $GOFILE

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct osMetric(pub u8);

pub const osMetricRemoveAll: osMetric = osMetric(0);
pub const osMetricMkdirAll: osMetric = osMetric(1);
pub const osMetricMkdir: osMetric = osMetric(2);
pub const osMetricRename: osMetric = osMetric(3);
pub const osMetricOpenFileW: osMetric = osMetric(4);
pub const osMetricOpenFileR: osMetric = osMetric(5);
pub const osMetricOpenFileWFd: osMetric = osMetric(6);
pub const osMetricOpenFileRFd: osMetric = osMetric(7);
pub const osMetricOpen: osMetric = osMetric(8);
pub const osMetricOpenFileDirectIO: osMetric = osMetric(9);
pub const osMetricLstat: osMetric = osMetric(10);
pub const osMetricRemove: osMetric = osMetric(11);
pub const osMetricStat: osMetric = osMetric(12);
pub const osMetricAccess: osMetric = osMetric(13);
pub const osMetricCreate: osMetric = osMetric(14);
pub const osMetricReadDirent: osMetric = osMetric(15);
pub const osMetricFdatasync: osMetric = osMetric(16);
pub const osMetricSync: osMetric = osMetric(17);

// .... add more

pub const osMetricLast: osMetric = osMetric(18);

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

pub struct osMetrics {
    // All fields must be accessed atomically and aligned.
    pub operations: [AtomicU64; 18],
    pub latency: [lockedLastMinuteLatency; 18],
}

impl Default for osMetrics {
    fn default() -> Self {
        osMetrics {
            operations: std::array::from_fn(|_| AtomicU64::new(0)),
            latency: std::array::from_fn(|_| lockedLastMinuteLatency::default()),
        }
    }
}

impl osMetrics {
    // time an os action.
    pub fn time(&self, s: osMetric) -> Box<dyn FnOnce() + Send + '_> {
        let startTime = Timestamp::now();
        Box::new(move || {
            let duration = startTime.elapsed();

            self.operations[s.0 as usize].fetch_add(1, Ordering::SeqCst);
            self.latency[s.0 as usize].add(duration);
        })
    }

    // incTime will increment time on metric s with a specific duration.
    pub fn incTime(&self, s: osMetric, d: Duration) {
        self.operations[s.0 as usize].fetch_add(1, Ordering::SeqCst);
        self.latency[s.0 as usize].add(d);
    }
}

pub fn osTrace(s: osMetric, startTime: Timestamp, duration: Duration, path: &str, err: Option<&Error>) -> madmin::TraceInfo {
    let mut errStr = String::new();
    if let Some(err) = err {
        errStr = err.to_string();
    }
    madmin::TraceInfo {
        TraceType: madmin::TraceOS,
        Time: startTime,
        NodeName: String::new(),
        FuncName: "os.".to_string() + &s.String(),
        Duration: duration,
        Path: path.to_string(),
        Error: errStr,
        ..Default::default()
    }
}

/// What a finished OS call reports: the closure returned by [`updateOSMetrics`], called with the call's error.
pub type OsCallDone<'a> = Box<dyn FnOnce(Option<&Error>) + Send + 'a>;

/// Starts timing an OS call of the drive of `host`; call the result when the call is done. With nobody listening on the
/// OS trace only the counters are updated, otherwise a trace event is published as well.
pub fn updateOSMetrics<'a>(host: &'a dyn XlStorageHost, s: osMetric, paths: &[&str]) -> OsCallDone<'a> {
    if host.trace().NumSubscribers(madmin::TraceOS) == 0 {
        let osAction = host.os_metrics().time(s);
        return Box::new(move |err: Option<&Error>| osAction());
    }

    let startTime = Timestamp::now();
    let paths: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
    Box::new(move |err: Option<&Error>| {
        let duration = startTime.elapsed();
        host.os_metrics().incTime(s, duration);
        let mut ti = osTrace(s, startTime, duration, &paths.join(" -> "), err);
        ti.NodeName = host.local_node_name();
        host.trace().Publish(ti);
    })
}

// NOTE: Go's `defer updateOSMetrics(..)(err)` evaluates `err` when the defer statement runs
// (always nil), so the deferred calls below pass None, 1:1.

// RemoveAll captures time taken to call the underlying os.RemoveAll
pub fn RemoveAll(host: &dyn XlStorageHost, dirPath: &str) -> Result<()> {
    let _defer = scopeguard::guard(updateOSMetrics(host, osMetricRemoveAll, &[dirPath]), |f| f(None));
    fsops::remove_all(dirPath).map_err(Into::into)
}

// Mkdir captures time taken to call os.Mkdir
pub fn Mkdir(host: &dyn XlStorageHost, dirPath: &str, mode: FileMode) -> Result<()> {
    let _defer = scopeguard::guard(updateOSMetrics(host, osMetricMkdir, &[dirPath]), |f| f(None));
    fsops::mkdir(dirPath, mode.0).map_err(Into::into)
}

// MkdirAll captures time taken to call os.MkdirAll
pub fn MkdirAll(host: &dyn XlStorageHost, dirPath: &str, mode: FileMode, baseDir: &str) -> Result<()> {
    let _defer = scopeguard::guard(updateOSMetrics(host, osMetricMkdirAll, &[dirPath]), |f| f(None));
    osMkdirAll(host, dirPath, mode, baseDir)
}

// Rename captures time taken to call os.Rename
pub fn Rename(host: &dyn XlStorageHost, src: &str, dst: &str) -> Result<()> {
    let _defer = scopeguard::guard(updateOSMetrics(host, osMetricRename, &[src, dst]), |f| f(None));
    RenameSys(src, dst)
}

// OpenFile captures time taken to call os.OpenFile
pub fn OpenFile(host: &dyn XlStorageHost, name: &str, flag: i32, perm: FileMode) -> Result<std::fs::File> {
    let metric = if flag & writeMode == writeMode { osMetricOpenFileW } else { osMetricOpenFileR };
    let _defer = scopeguard::guard(updateOSMetrics(host, metric, &[name]), |f| f(None));
    fsops::open_file(name, flag, perm.0).map_err(Into::into)
}

// Access captures time taken to call syscall.Access()
// on windows, plan9 and solaris syscall.Access uses
// os.Lstat()
pub fn Access(host: &dyn XlStorageHost, name: &str) -> Result<()> {
    let _defer = scopeguard::guard(updateOSMetrics(host, osMetricAccess, &[name]), |f| f(None));
    access(host, name)
}

// Open captures time taken to call os.Open
pub fn Open(host: &dyn XlStorageHost, name: &str) -> Result<std::fs::File> {
    let _defer = scopeguard::guard(updateOSMetrics(host, osMetricOpen, &[name]), |f| f(None));
    fsops::open_file(name, oflag::RDONLY, 0).map_err(Into::into)
}

// OpenFileDirectIO captures time taken to call disk.OpenFileDirectIO
pub fn OpenFileDirectIO(host: &dyn XlStorageHost, name: &str, flag: i32, perm: FileMode) -> Result<std::fs::File> {
    let _defer = scopeguard::guard(updateOSMetrics(host, osMetricOpenFileDirectIO, &[name]), |f| f(None));
    disk::OpenFileDirectIO(name, flag, perm.0)
}

// modTime is the modification time of a stat result (the zero time where the platform has none).
pub fn modTime(md: &std::fs::Metadata) -> Timestamp {
    md.modified().map(Timestamp::from).unwrap_or_default()
}

// Lstat captures time taken to call os.Lstat
pub fn Lstat(host: &dyn XlStorageHost, name: &str) -> Result<std::fs::Metadata> {
    let _defer = scopeguard::guard(updateOSMetrics(host, osMetricLstat, &[name]), |f| f(None));
    std::fs::symlink_metadata(name).map_err(Into::into)
}

// Remove captures time taken to call os.Remove
pub fn Remove(host: &dyn XlStorageHost, deletePath: &str) -> Result<()> {
    let _defer = scopeguard::guard(updateOSMetrics(host, osMetricRemove, &[deletePath]), |f| f(None));
    fsops::remove(deletePath).map_err(Into::into)
}

// Stat captures time taken to call os.Stat
pub fn Stat(host: &dyn XlStorageHost, name: &str) -> Result<std::fs::Metadata> {
    let _defer = scopeguard::guard(updateOSMetrics(host, osMetricStat, &[name]), |f| f(None));
    std::fs::metadata(name).map_err(Into::into)
}

// Create captures time taken to call os.Create
pub fn Create(host: &dyn XlStorageHost, name: &str) -> Result<std::fs::File> {
    let _defer = scopeguard::guard(updateOSMetrics(host, osMetricCreate, &[name]), |f| f(None));
    fsops::open_file(name, oflag::RDWR | oflag::CREATE | oflag::TRUNC, 0o666).map_err(Into::into)
}

// Fdatasync captures time taken to call Fdatasync
pub fn Fdatasync(host: &dyn XlStorageHost, f: &std::fs::File, name: &str) -> Result<()> {
    let _defer = scopeguard::guard(updateOSMetrics(host, osMetricFdatasync, &[name]), |f| f(None));
    disk::Fdatasync(f)
}

impl osMetrics {
    // report returns all os metrics.
    pub fn report(&self) -> madmin::OSMetrics {
        let mut m = madmin::OSMetrics::default();
        m.CollectedAt = Timestamp::now();
        m.LifeTimeOps = Some(HashMap::with_capacity(osMetricLast.0 as usize));
        for i in 0..osMetricLast.0 {
            let i = osMetric(i);
            let n = self.operations[i.0 as usize].load(Ordering::SeqCst);
            if n > 0 {
                m.LifeTimeOps.as_mut().unwrap().insert(i.String(), n);
            }
        }
        if m.LifeTimeOps.as_ref().unwrap().len() == 0 {
            m.LifeTimeOps = None;
        }

        m.LastMinute.Operations = Some(HashMap::with_capacity(osMetricLast.0 as usize));
        for i in 0..osMetricLast.0 {
            let i = osMetric(i);
            let lm = self.latency[i.0 as usize].total();
            if lm.N > 0 {
                m.LastMinute.Operations.as_mut().unwrap().insert(i.String(), lm.asTimedAction());
            }
        }
        if m.LastMinute.Operations.as_ref().unwrap().len() == 0 {
            m.LastMinute.Operations = None;
        }

        m
    }
}
