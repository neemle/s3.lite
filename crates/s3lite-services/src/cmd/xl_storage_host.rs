//! The host of the local drives (`s3lite_xl_storage::host::XlStorageHost`): reads the drive config, the node name, the
//! mode switches, the trace bus and the OS counters from the process state on every call (the state is set late in the
//! boot sequence and the drive config is reloadable), and calls the data scanner, the directory walker, the
//! `format.json` migration and the start-up cleanup of the engine back. One stateless value serves every drive; the
//! drives keep the host they are opened with and nothing is installed process-wide. Composition code passes
//! [`rootXlStorageHost`]; tests build their own host.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_xl_storage::host::{NsScanRequest, TraceBus, WalkDirWriter, XlStorageHost};
use std::sync::atomic::Ordering;
use std::time::Duration;

/// The host of the drives of the running server.
pub struct RootXlStorageHost;

#[async_trait::async_trait]
impl XlStorageHost for RootXlStorageHost {
    fn drive_max_timeout(&self) -> Duration {
        app().cfg.drive_config.read().GetMaxTimeout()
    }

    fn local_node_name(&self) -> String {
        app().rt.local_node_name.read().clone()
    }

    fn trace(&self) -> TraceBus {
        (*app().tele.trace).clone()
    }

    fn os_metrics(&self) -> &osMetrics {
        &app().tele.os_metrics
    }

    fn is_testing(&self) -> bool {
        app().rt.is_testing.load(Ordering::SeqCst)
    }

    fn is_cicd(&self) -> bool {
        app().rt.is_cicd.load(Ordering::SeqCst)
    }

    fn is_erasure_sd(&self) -> bool {
        app().rt.is_erasure_sd.load(Ordering::SeqCst)
    }

    fn fs_osync(&self) -> bool {
        app().rt.fso_sync.load(Ordering::SeqCst)
    }

    fn root_disk_threshold(&self) -> u64 {
        app().rt.root_disk_threshold.load(Ordering::SeqCst)
    }

    fn drive_active_monitoring(&self) -> bool {
        *app().life.drive_monitoring
    }

    fn inline_block(&self) -> i64 {
        app().cfg.storage_class.read().InlineBlock()
    }

    fn odirect_enabled(&self) -> bool {
        app().cfg.api_config.odirectEnabled()
    }

    fn get_byte_buffer(&self, cap: usize) -> Vec<u8> {
        crate::internal::grid::GetByteBufferCap(cap)
    }

    fn scanner_should_sleep(&self) -> bool {
        app().scanner.scanner_idle_mode.load(Ordering::SeqCst) == 0
    }

    async fn ns_scanner(&self, disk: &Arc<xlStorage>, ctx: &Ctx, req: NsScanRequest) -> anyhow::Result<dataUsageCache> {
        xlStorageNSScanner(disk, ctx, req).await
    }

    async fn walk_dir(&self, disk: &xlStorage, ctx: &Ctx, opts: WalkDirOptions, wr: WalkDirWriter) -> anyhow::Result<()> {
        xlStorageWalkDir(disk, ctx, opts, wr).await
    }

    fn format_migrate(&self, export: &str) -> anyhow::Result<(Vec<u8>, std::fs::Metadata)> {
        formatErasureMigrate(export, &RootEngineHost::new())
    }

    fn cleanup_tmp(&self, disk_path: &str) {
        bgFormatErasureCleanupTmp(disk_path)
    }
}

/// The host of the local drives of the running server.
pub fn rootXlStorageHost() -> Arc<dyn XlStorageHost> {
    Arc::new(RootXlStorageHost)
}
