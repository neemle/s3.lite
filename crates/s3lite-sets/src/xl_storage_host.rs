//! The host of the local drives (`s3lite_xl_storage::host::XlStorageHost`): reads the drive config, the node name, the
//! mode switches, the trace bus and the OS counters from the state it was built over on every call (the state is set
//! late in the boot sequence and the drive config is reloadable), and calls the data scanner, the directory walker,
//! the `format.json` migration and the start-up cleanup of the engine back. The value is two words (a reference to
//! the state) and `Copy`; the drives keep the host they are opened with and nothing is installed process-wide. The
//! composition code builds it with [`RootXlStorageHost::of`] (`ObjectLayerDeps::from_state`, the storage REST
//! registration, `ScannerService::of`); tests build their own host.
#![warn(unused_must_use)]
use s3lite_service_core::cmd::HostPorts;
use std::sync::Arc;
use crate::cmd::AppState;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_xl_storage::cmd::OsMetrics;
use crate::cmd::RootEngineHost;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_xl_storage::cmd::XlStorage;
use crate::cmd::bg_format_erasure_cleanup_tmp;
use s3lite_erasure::cmd::format_erasure_migrate;
use crate::cmd::xl_storage_ns_scanner;
use crate::cmd::xl_storage_walk_dir;
use s3lite_ctx::Ctx;
use s3lite_xl_storage::host::{NsScanRequest, TraceBus, WalkDirWriter, XlStorageHost};
use std::sync::atomic::Ordering;
use std::time::Duration;




/// The host of the drives of the running server: reads the live state it was built over on every call.
#[derive(Clone, Copy)]
pub struct RootXlStorageHost {
    pub app: &'static AppState,

    pub host: HostPorts<'static>,
}

impl RootXlStorageHost {
    /// The host over a process state (built by the composition root).
    pub fn of(app: &'static AppState) -> Self {
        Self { app, host: app.host_ports() }
    }
}

#[async_trait::async_trait]
impl XlStorageHost for RootXlStorageHost {
    fn drive_max_timeout(&self) -> Duration {
        self.host.drive_config.snapshot().get_max_timeout()
    }

    fn local_node_name(&self) -> String {
        self.host.node.local_node_name()
    }

    fn trace(&self) -> TraceBus {
        (*self.app.tele.trace).clone()
    }

    fn os_metrics(&self) -> &OsMetrics {
        &self.app.tele.os_metrics
    }

    fn meta_prefix(&self) -> MetaPrefix {
        self.host.node.meta_prefix()
    }

    fn xl_meta_settings(&self) -> s3lite_types::cmd::XlMetaSettings {
        s3lite_types::cmd::XlMetaSettings {
            meta_prefix: self.host.node.meta_prefix(),
            version_unix: self.app.host_ports().tuning.version_unix(),
            max_versions: self.host.api.snapshot().get_object_max_versions(),
        }
    }

    fn is_testing(&self) -> bool {
        self.host.node.is_testing()
    }

    fn is_cicd(&self) -> bool {
        self.host.node.is_cicd()
    }

    fn is_erasure_sd(&self) -> bool {
        self.host.node.is_erasure_sd()
    }

    fn fs_osync(&self) -> bool {
        self.app.host_ports().tuning.fso_sync()
    }

    fn root_disk_threshold(&self) -> u64 {
        self.app.host_ports().tuning.root_disk_threshold()
    }

    fn drive_active_monitoring(&self) -> bool {
        *self.app.life.drive_monitoring
    }

    fn inline_block(&self) -> i64 {
        self.host.storage_class.snapshot().inline_block()
    }

    fn odirect_enabled(&self) -> bool {
        self.host.api.snapshot().odirect_enabled()
    }

    fn get_byte_buffer(&self, cap: usize) -> Vec<u8> {
        s3lite_grid::internal::grid::get_byte_buffer_cap(cap)
    }

    fn scanner_should_sleep(&self) -> bool {
        self.app.scanner.scanner_idle_mode.load(Ordering::SeqCst) == 0
    }

    async fn ns_scanner(&self, disk: &Arc<XlStorage>, ctx: &Ctx, request: NsScanRequest) -> anyhow::Result<DataUsageCache> {
        xl_storage_ns_scanner(self.app, disk, ctx, request).await
    }

    async fn walk_dir(&self, disk: &XlStorage, ctx: &Ctx, options: WalkDirOptions, wr: WalkDirWriter) -> anyhow::Result<()> {
        xl_storage_walk_dir(disk, ctx, options, wr).await
    }

    fn format_migrate(&self, export: &str, _sys: &SysDirs) -> anyhow::Result<(Vec<u8>, std::fs::Metadata)> {
        format_erasure_migrate(export, &RootEngineHost::of(self.app))
    }

    fn cleanup_tmp(&self, disk_path: &str, sys_dirs: &SysDirs) {
        bg_format_erasure_cleanup_tmp(*self, disk_path, sys_dirs)
    }
}

#[cfg(test)]
#[path = "xl_storage_host_tests.rs"]
pub(crate) mod tests;
