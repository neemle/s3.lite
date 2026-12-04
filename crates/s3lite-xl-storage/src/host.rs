//! What the local drive needs from the server that owns it (hook seam, W4).
//!
//! The Go code reads a handful of statics from inside the drive code: the per-call drive timeout
//! (`globalDriveConfig`), the node name and the trace pub/sub (`globalLocalNodeName`, `globalTrace`), the CI /
//! single-drive / sync switches (`globalIsCICD`, `globalIsErasureSD`, `globalFSOSync`, `globalRootDiskThreshold`,
//! `globalDriveMonitoring`), two config values (`globalStorageClass` inline block, `globalAPIConfig` O_DIRECT), the
//! OS call counters (`globalOSMetrics`) and the grid byte-buffer pool. Statics do not move into a library crate:
//! [`XlStorageHost`] lists exactly what the drive needs, and the composition code hands an implementation to
//! `newXLStorage` (the drive keeps it as `host`, the OS call wrappers of `os_instrumented` take it as their first
//! argument).
//!
//! Four more methods are *engine hooks*: work that belongs to the erasure layer or to the application services and
//! that the drive only triggers. [`XlStorageHost::ns_scanner`] runs the data scanner over the drive (it needs the
//! lifecycle, replication, object-lock and versioning services), [`XlStorageHost::walk_dir`] streams a sorted listing
//! (the metacache walker), [`XlStorageHost::format_migrate`] upgrades an old `format.json` in place and
//! [`XlStorageHost::cleanup_tmp`] clears the temporary area of a drive on start-up.
//!
//! [`DefaultXlStorageHost`] (library use, unit tests) answers with the value the static has before the server starts:
//! the default drive timeout, no node name, a bus and OS counters of its own, no CI / single-drive / sync mode, root
//! disk threshold `0`, active monitoring as the `_S3LITE_DRIVE_ACTIVE_MONITORING` variable says (on by default), the
//! default inline block, no O_DIRECT, a plain heap buffer, a throttled scanner, a scanner and a walker that report
//! "not installed", a `format.json` that is read as it is (no migration) and no temporary-area cleanup.
use crate::cmd::{OsMetrics, XlStorage};
use anyhow::anyhow;
use crate::prelude::Result;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use std::sync::Arc;
use std::time::Duration;
use s3lite_config::internal::config::{drive, storageclass};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pubsub::{self, PubSub};
use s3lite_admin_types as admin_types;
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry};
use tokio::sync::mpsc;

/// The trace bus type (`globalTrace`).
pub type TraceBus = Arc<PubSub<admin_types::TraceInfo, admin_types::TraceType>>;

/// One data-scanner run over a drive (what the root's scanner hook receives).
pub struct NsScanRequest {
    /// The usage cache of the bucket being scanned.
    pub cache: DataUsageCache,
    /// Receives the entries found while scanning (closed by the scanner when it returns).
    pub updates: Option<mpsc::Sender<DataUsageEntry>>,
    /// Normal or deep (bitrot) scan.
    pub scan_mode: admin_types::HealScanMode,
    /// Whether the scanner should sleep between folders.
    pub we_sleep: Arc<dyn Fn() -> bool + Send + Sync>,
}

/// The sink a directory walk streams its entries to (`WalkDirWriter`).
pub type WalkDirWriter = Box<dyn tokio::io::AsyncWrite + Unpin + Send>;

/// The calls of the drive to the operating system that a host can make fail (see [`XlStorageHost::os_fault`]): the
/// calls on a file that was opened a moment ago, the reads of a directory and the probes of the volume. They are the
/// places where the OS can answer an error although the call before it worked, which a unit test cannot wait for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OsCall {
    /// `mkdir(2)` of the instrumented `mkdir`.
    Mkdir,
    /// `rename(2)` of the instrumented `rename`.
    Rename,
    /// `unlink(2)` / `rmdir(2)` of the instrumented `remove_entries`.
    Remove,
    /// `fdatasync(2)` of a file that was written.
    Fdatasync,
    /// `fstat(2)` of an opened file.
    Fstat,
    /// `dup(2)` of an opened file (`File::try_clone`).
    Dup,
    /// The `getdents(2)` that yields the next entry of a directory.
    ReadDirEntry,
    /// The type of a directory entry (`DirEntry::file_type`).
    EntryType,
    /// `statfs(2)` and `stat(2)` of the drive for its DiskInfo.
    Statfs,
    /// `stat(2)` of the drive and of `/` for the root-disk check.
    RootDiskStat,
    /// `write(2)` of the aligned buffer of the O_DIRECT probe.
    DirectProbeWrite,
}

/// What the local drive needs from the running server. The methods with a body have the pre-start default documented
/// in the module; the trace bus and the OS counters are state, so the implementation owns them.
#[async_trait::async_trait]
pub trait XlStorageHost: Send + Sync + 'static {
    /// The prefix of internal metadata keys stored in `xl.meta` (`S3LITE_INTERNAL_META_PREFIX`; versions are written
    /// with it and read under either spelling).
    fn meta_prefix(&self) -> s3lite_kernel::domain::kernel::metaprefix::MetaPrefix {
        s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::default()
    }
    /// What an `xl.meta` the drive builds writes: the prefix of [`Self::meta_prefix`], the release stamp of the version
    /// entries (`globalVersionUnix`) and the limit of versions per object (`globalAPIConfig.getObjectMaxVersions()`),
    /// read live on every call. The pre-start default is stamp `0` and unlimited versions.
    fn xl_meta_settings(&self) -> s3lite_types::cmd::XlMetaSettings {
        s3lite_types::cmd::XlMetaSettings { meta_prefix: self.meta_prefix(), ..Default::default() }
    }
    /// `globalDriveConfig.GetMaxTimeout()`: the per-call drive operation timeout.
    fn drive_max_timeout(&self) -> Duration {
        drive::Config::default().get_max_timeout()
    }
    /// `globalLocalNodeName`: the name of this node as shown in traces and logs.
    fn local_node_name(&self) -> String {
        String::new()
    }
    /// `globalTrace`: the trace bus drive and OS calls publish to.
    fn trace(&self) -> TraceBus;
    /// `globalOSMetrics`: the counters of the OS calls of every drive of the node.
    fn os_metrics(&self) -> &OsMetrics;
    /// `globalIsTesting`: running inside a test.
    fn is_testing(&self) -> bool {
        false
    }
    /// `globalIsCICD`: running in CI (no root-disk check, no O_DIRECT probe cleanup).
    fn is_cicd(&self) -> bool {
        false
    }
    /// `globalIsErasureSD`: single-drive erasure mode (no O_DIRECT, no root-disk check).
    fn is_erasure_sd(&self) -> bool {
        false
    }
    /// `globalFSOSync`: sync the filesystem after every write.
    fn fs_osync(&self) -> bool {
        false
    }
    /// `globalRootDiskThreshold`: drives at most this big are treated as the root disk (0: use the device check).
    fn root_disk_threshold(&self) -> u64 {
        0
    }
    /// `globalDriveMonitoring`: actively probe drive writability in the background.
    fn drive_active_monitoring(&self) -> bool {
        s3lite_kernel::pkg::env::get_value("_S3LITE_DRIVE_ACTIVE_MONITORING", "on") == "on"
    }
    /// `globalStorageClass.InlineBlock()`: objects up to this size are stored inline in xl.meta.
    fn inline_block(&self) -> i64 {
        storageclass::Config::default().inline_block()
    }
    /// `globalAPIConfig.odirectEnabled()`: use O_DIRECT for reads and writes where the drive supports it.
    fn odirect_enabled(&self) -> bool {
        false
    }
    /// A zero-length byte buffer with at least `cap` capacity (the grid pool in the server).
    fn get_byte_buffer(&self, cap: usize) -> Vec<u8> {
        Vec::with_capacity(cap)
    }
    /// Engine hook: runs the data scanner over `disk`. Without an installed scanner the call fails.
    async fn ns_scanner(&self, _disk: &Arc<XlStorage>, _ctx: &Ctx, request: NsScanRequest) -> Result<DataUsageCache> {
        crate::support::close_updates(request.updates);
        Err(anyhow!("data scanner is not installed"))
    }
    /// `scannerIdleMode`: whether the scanner should sleep between folders (throttled mode).
    fn scanner_should_sleep(&self) -> bool {
        true
    }
    /// Engine hook: streams the sorted listing entries below `opts.BaseDir` of `disk` to `wr` (the metacache walker).
    /// Without an installed walker the call fails.
    async fn walk_dir(&self, _disk: &XlStorage, _ctx: &Ctx, _opts: WalkDirOptions, _wr: WalkDirWriter) -> Result<()> {
        Err(anyhow!("directory walker is not installed"))
    }
    /// Engine hook: migrates the `format.json` below `export` to the current version and returns its bytes and file
    /// info.
    /// The default reads the file as it is.
    fn format_migrate(&self, export: &str, sys_dirs: &SysDirs) -> Result<(Vec<u8>, std::fs::Metadata)> {
        crate::support::read_format_file(export, sys_dirs)
    }
    /// Engine hook: moves the temporary area of the drive at `disk_path` aside on start-up (default: nothing).
    fn cleanup_tmp(&self, _disk_path: &str, _sys: &SysDirs) {}
    /// Fault seam: the error the operating system answers for `call` on `path`, or `None` to let the real call run
    /// (the default; a server never injects). A host that answers an error makes the drive meet, in a unit test, the
    /// failure that the OS can really answer for a call that worked a moment before.
    fn os_fault(&self, _call: OsCall, _path: &str) -> Option<std::io::Error> {
        None
    }
}

/// The host of library use and tests: the pre-start defaults, with a trace bus and OS counters of its own.
pub struct DefaultXlStorageHost {
    trace: TraceBus,
    os_metrics: OsMetrics,
}

impl DefaultXlStorageHost {
    pub fn new() -> Self {
        Self { trace: pubsub::new::<admin_types::TraceInfo, admin_types::TraceType>(8), os_metrics: OsMetrics::default() }
    }
}

impl Default for DefaultXlStorageHost {
    fn default() -> Self {
        Self::new()
    }
}

impl XlStorageHost for DefaultXlStorageHost {
    fn trace(&self) -> TraceBus {
        self.trace.clone()
    }

    fn os_metrics(&self) -> &OsMetrics {
        &self.os_metrics
    }
}
