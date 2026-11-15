//! The process-wide state the local drive reads (hook seam, W4).
//!
//! The Go code reads a handful of statics from inside the drive code: the per-call drive timeout
//! (`globalDriveConfig`), the node name and the trace pub/sub (`globalLocalNodeName`, `globalTrace`), the CI /
//! single-drive / sync switches (`globalIsCICD`, `globalIsErasureSD`, `globalFSOSync`, `globalRootDiskThreshold`,
//! `globalDriveMonitoring`), two config values (`globalStorageClass` inline block, `globalAPIConfig` O_DIRECT) and
//! the grid byte-buffer pool. Statics do not move into a library crate. Instead the drive calls [`env`], and the root
//! installs an implementation of [`XlStorageEnv`] once at bootstrap ([`set_env`]; the same pattern as `ServerEnv` of
//! `s3lite-types`).
//!
//! Four more methods are *engine hooks*: work that belongs to the erasure layer or to the application services and
//! that the drive only triggers. [`XlStorageEnv::ns_scanner`] runs the data scanner over the drive (it needs the
//! lifecycle, replication, object-lock and versioning services), [`XlStorageEnv::walk_dir`] streams a sorted listing
//! (the metacache walker), [`XlStorageEnv::format_migrate`] upgrades an old `format.json` in place and
//! [`XlStorageEnv::cleanup_tmp`] clears the temporary area of a drive on start-up.
//!
//! Before an environment is installed (library use, unit tests) every method answers with the value the static has
//! before the server starts: the default drive timeout, no node name, an empty trace bus, no CI / single-drive / sync
//! mode, root disk threshold `0`, active monitoring as the `_MINIO_DRIVE_ACTIVE_MONITORING` variable says (on by
//! default), the default inline block, no O_DIRECT, a plain heap buffer, a throttled scanner, a scanner and a walker
//! that report "not installed", a `format.json` that is read as it is (no migration) and no temporary-area cleanup.
//! The environment is installed at most once; later calls are ignored.
use crate::cmd::xlStorage;
use crate::prelude::*;
use once_cell::sync::{Lazy, OnceCell};
use s3lite_config::internal::config::{drive, storageclass};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pubsub::{self, PubSub};
use s3lite_madmin as madmin;
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::usage_cache::{dataUsageCache, dataUsageEntry};
use tokio::sync::mpsc;

/// The trace bus type (`globalTrace`).
pub type TraceBus = Arc<PubSub<madmin::TraceInfo, madmin::TraceType>>;

/// One data-scanner run over a drive (what the root's scanner hook receives).
pub struct NsScanRequest {
    /// The usage cache of the bucket being scanned.
    pub cache: dataUsageCache,
    /// Receives the entries found while scanning (closed by the scanner when it returns).
    pub updates: Option<mpsc::Sender<dataUsageEntry>>,
    /// Normal or deep (bitrot) scan.
    pub scanMode: madmin::HealScanMode,
    /// Whether the scanner should sleep between folders.
    pub weSleep: Arc<dyn Fn() -> bool + Send + Sync>,
}

/// The sink a directory walk streams its entries to (`WalkDirWriter`).
pub type WalkDirWriter = Box<dyn tokio::io::AsyncWrite + Unpin + Send>;

/// What the local drive needs from the running server. Every method has the pre-start default documented in the module.
#[async_trait::async_trait]
pub trait XlStorageEnv: Send + Sync + 'static {
    /// `globalDriveConfig.GetMaxTimeout()`: the per-call drive operation timeout.
    fn drive_max_timeout(&self) -> Duration {
        drive::Config::default().GetMaxTimeout()
    }
    /// `globalLocalNodeName`: the name of this node as shown in traces and logs.
    fn local_node_name(&self) -> String {
        String::new()
    }
    /// `globalTrace`: the trace bus drive and OS calls publish to.
    fn trace(&self) -> TraceBus {
        static BUS: Lazy<TraceBus> = Lazy::new(|| pubsub::New::<madmin::TraceInfo, madmin::TraceType>(8));
        BUS.clone()
    }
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
        s3lite_kernel::pkg::env::Get("_MINIO_DRIVE_ACTIVE_MONITORING", "on") == "on"
    }
    /// `globalStorageClass.InlineBlock()`: objects up to this size are stored inline in xl.meta.
    fn inline_block(&self) -> i64 {
        storageclass::Config::default().InlineBlock()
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
    async fn ns_scanner(&self, _disk: &Arc<xlStorage>, _ctx: &Ctx, req: NsScanRequest) -> Result<dataUsageCache> {
        crate::support::closeUpdates(req.updates);
        Err(anyhow!("data scanner is not installed"))
    }
    /// `scannerIdleMode`: whether the scanner should sleep between folders (throttled mode).
    fn scanner_should_sleep(&self) -> bool {
        true
    }
    /// Engine hook: streams the sorted listing entries below `opts.BaseDir` of `disk` to `wr` (the metacache walker).
    /// Without an installed walker the call fails.
    async fn walk_dir(&self, _disk: &xlStorage, _ctx: &Ctx, _opts: WalkDirOptions, _wr: WalkDirWriter) -> Result<()> {
        Err(anyhow!("directory walker is not installed"))
    }
    /// Engine hook: migrates the `format.json` below `export` to the current version and returns its bytes and file
    /// info.
    /// The default reads the file as it is.
    fn format_migrate(&self, export: &str) -> Result<(Vec<u8>, std::fs::Metadata)> {
        crate::support::readFormatFile(export)
    }
    /// Engine hook: moves the temporary area of the drive at `disk_path` aside on start-up (default: nothing).
    fn cleanup_tmp(&self, _disk_path: &str) {}
}

struct PreStartEnv;
impl XlStorageEnv for PreStartEnv {}

static ENV: OnceCell<&'static dyn XlStorageEnv> = OnceCell::new();
static PRE_START: PreStartEnv = PreStartEnv;

/// Installs the server environment; returns false (and keeps the first one) when one is already installed.
pub fn set_env(env: &'static dyn XlStorageEnv) -> bool {
    ENV.set(env).is_ok()
}

/// The installed environment, or the pre-start defaults.
pub fn env() -> &'static dyn XlStorageEnv {
    match ENV.get() {
        Some(e) => *e,
        None => &PRE_START,
    }
}
