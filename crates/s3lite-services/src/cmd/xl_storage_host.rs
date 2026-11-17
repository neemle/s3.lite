//! The host of the local drives (`s3lite_xl_storage::host::XlStorageHost`): reads the drive config, the node name, the
//! mode switches, the trace bus and the OS counters from the state it was built over on every call (the state is set
//! late in the boot sequence and the drive config is reloadable), and calls the data scanner, the directory walker,
//! the `format.json` migration and the start-up cleanup of the engine back. The value is two words (a reference to
//! the state) and `Copy`; the drives keep the host they are opened with and nothing is installed process-wide. The
//! composition code builds it with [`RootXlStorageHost::of`] (`ObjectLayerDeps::from_state`, the storage REST
//! registration, `ScannerService::of`); tests build their own host.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_xl_storage::host::{NsScanRequest, TraceBus, WalkDirWriter, XlStorageHost};
use std::sync::atomic::Ordering;
use std::time::Duration;

/// The host of the drives of the running server: reads the live state it was built over on every call.
#[derive(Clone, Copy)]
pub struct RootXlStorageHost {
    app: &'static AppState,
}

impl RootXlStorageHost {
    /// The host over a process state (built by the composition root).
    pub fn of(app: &'static AppState) -> Self {
        Self { app }
    }
}

#[async_trait::async_trait]
impl XlStorageHost for RootXlStorageHost {
    fn drive_max_timeout(&self) -> Duration {
        self.app.cfg.drive_config.read().GetMaxTimeout()
    }

    fn local_node_name(&self) -> String {
        self.app.rt.local_node_name.read().clone()
    }

    fn trace(&self) -> TraceBus {
        (*self.app.tele.trace).clone()
    }

    fn os_metrics(&self) -> &osMetrics {
        &self.app.tele.os_metrics
    }

    fn meta_prefix(&self) -> MetaPrefix {
        self.app.rt.meta_prefix()
    }

    fn xl_meta_settings(&self) -> s3lite_types::cmd::XlMetaSettings {
        s3lite_types::cmd::XlMetaSettings {
            meta_prefix: self.app.rt.meta_prefix(),
            version_unix: self.app.rt.version_unix.load(Ordering::SeqCst),
            max_versions: self.app.cfg.api_config.getObjectMaxVersions(),
        }
    }

    fn is_testing(&self) -> bool {
        self.app.rt.is_testing.load(Ordering::SeqCst)
    }

    fn is_cicd(&self) -> bool {
        self.app.rt.is_cicd.load(Ordering::SeqCst)
    }

    fn is_erasure_sd(&self) -> bool {
        self.app.rt.is_erasure_sd.load(Ordering::SeqCst)
    }

    fn fs_osync(&self) -> bool {
        self.app.rt.fso_sync.load(Ordering::SeqCst)
    }

    fn root_disk_threshold(&self) -> u64 {
        self.app.rt.root_disk_threshold.load(Ordering::SeqCst)
    }

    fn drive_active_monitoring(&self) -> bool {
        *self.app.life.drive_monitoring
    }

    fn inline_block(&self) -> i64 {
        self.app.cfg.storage_class.read().InlineBlock()
    }

    fn odirect_enabled(&self) -> bool {
        self.app.cfg.api_config.odirectEnabled()
    }

    fn get_byte_buffer(&self, cap: usize) -> Vec<u8> {
        crate::internal::grid::GetByteBufferCap(cap)
    }

    fn scanner_should_sleep(&self) -> bool {
        self.app.scanner.scanner_idle_mode.load(Ordering::SeqCst) == 0
    }

    async fn ns_scanner(&self, disk: &Arc<xlStorage>, ctx: &Ctx, req: NsScanRequest) -> anyhow::Result<dataUsageCache> {
        xlStorageNSScanner(self.app, disk, ctx, req).await
    }

    async fn walk_dir(&self, disk: &xlStorage, ctx: &Ctx, opts: WalkDirOptions, wr: WalkDirWriter) -> anyhow::Result<()> {
        xlStorageWalkDir(disk, ctx, opts, wr).await
    }

    fn format_migrate(&self, export: &str, _sys: &SysDirs) -> anyhow::Result<(Vec<u8>, std::fs::Metadata)> {
        formatErasureMigrate(export, &RootEngineHost::of(self.app))
    }

    fn cleanup_tmp(&self, disk_path: &str, sys: &SysDirs) {
        bgFormatErasureCleanupTmp(*self, disk_path, sys)
    }
}


