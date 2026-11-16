//! Installs the environment of `s3lite-xl-storage` (`s3lite_xl_storage::env`): the local drive reads the process-wide
//! state of the root (drive config, node name, trace bus, CI / single-drive switches, ...) through the `XlStorageEnv` hook,
//! because statics do not move into a library crate, and calls the engine back for the data scanner, the directory walker,
//! the `format.json` migration and the start-up cleanup. Called once from `init_all`; the implementation is stateless and
//! reads the live statics.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::cmd::*;
use super::lower::*;
use s3lite_ctx::Ctx;
use s3lite_xl_storage::env::{set_env, NsScanRequest, TraceBus, WalkDirWriter, XlStorageEnv};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

struct RootXlStorageEnv;

#[async_trait::async_trait]
impl XlStorageEnv for RootXlStorageEnv {
    fn drive_max_timeout(&self) -> Duration {
        app().cfg.drive_config.read().GetMaxTimeout()
    }

    fn local_node_name(&self) -> String {
        app().rt.local_node_name.read().clone()
    }

    fn trace(&self) -> TraceBus {
        (*app().tele.trace).clone()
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

static ROOT_XL_STORAGE_ENV: RootXlStorageEnv = RootXlStorageEnv;

/// Hands the root's process-wide state and engine hooks to `s3lite-xl-storage`; false when an environment was installed
/// before.
pub fn install_xl_storage_env() -> bool {
    set_env(&ROOT_XL_STORAGE_ENV)
}
