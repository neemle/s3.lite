//! The host services the erasure engine needs and cannot link itself.
//!
//! The Go engine reads several statics from inside the erasure code and calls `newStorageAPI`, `renameAll` and
//! `healingTracker.save`, which live in sibling crates (`s3lite-xl-storage`, `s3lite-rpc-client`) or in the heal service
//! of the root. The engine cannot link any of them, so it declares what it needs as the trait [`EngineHost`] and the
//! functions that need a service take it as an argument (`newBitrotWriter` the drive timeout, `initStorageDisksWithErrors`
//! the drive factory, `saveFormatErasure` / `fixFormatErasureV3` the tracker store, `formatErasureMigrate` the renamer).
//! There is no process-wide installer: whoever calls the engine owns its host, so two engines with different hosts can
//! share a process and a test builds exactly the host it needs.
//!
//! [`DefaultEngineHost`] answers with the value the static has before the server starts (library use, unit tests).
use anyhow::anyhow;
use crate::prelude::Result;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_config::internal::config::drive;
use s3lite_ctx::Ctx;
use async_trait::async_trait;
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::endpoint::Endpoint;
use s3lite_types::cmd::storage_errors::StorageError;

/// What the engine needs from the running server. Every method has the pre-start default documented on it.
#[async_trait::async_trait]
pub trait EngineHost: Send + Sync + 'static {
    /// `globalDriveConfig.GetMaxTimeout()`: the per-call drive operation timeout.
    fn drive_max_timeout(&self) -> Duration {
        drive::Config::default().get_max_timeout()
    }
    /// The system directory of this deployment (`.s3lite.sys` unless `S3LITE_SYS_DIR` says otherwise); the default is
    /// the standard name.
    fn sys_dirs(&self) -> SysDirs {
        SysDirs::standard()
    }
    /// Engine hook (`renameAll`): renames `src` to `dst`, creating the parent directories of `dst` below `base_dir`.
    /// The default is the plain filesystem call (a missing source is `FileNotFound`); the root supplies the
    /// drive's reliable rename with its error mapping.
    fn rename_all(&self, source: &str, destination: &str, _base_dir: &str) -> Result<()> {
        let _ = std::fs::create_dir_all(std::path::Path::new(destination).parent().unwrap_or(std::path::Path::new("")));
        std::fs::rename(source, destination).map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => anyhow::Error::new(StorageError::FileNotFound),
            _ => anyhow::Error::new(error),
        })
    }
    /// Engine hook (`healingTracker.save`): persists the healing tracker of a freshly formatted drive (and publishes
    /// it to the background heal state). The tracker store belongs to the heal service, so the default host
    /// fails the save.
    async fn save_healing_tracker(&self, _ctx: &Ctx, _tracker: &mut HealingTracker) -> Result<()> {
        Err(anyhow!("healing tracker store is not installed"))
    }
    /// Engine hook (`newStorageAPI`): opens the drive behind `endpoint`, the local drive (`xlStorage` plus the disk-id
    /// wrapper) or the remote one (grid storage client). The engine cannot link either adapter (sibling crates), so
    /// the root builds the drive. The default host cannot open a drive.
    fn new_storage_api(&self, _endpoint: Endpoint, _opts: StorageOpts) -> Result<Arc<dyn StorageAPI>> {
        Err(anyhow!("storage adapters are not installed"))
    }
}

/// Options of [`EngineHost::new_storage_api`] (`storageOpts`).
#[derive(Clone, Debug, Default)]
pub struct StorageOpts {
    /// Clear the temporary area of a local drive on open.
    pub clean_up: bool,
    /// Run the background health check of the drive.
    pub health_check: bool,
}

/// The host of a library user or a test: every method is the pre-start default.
pub struct DefaultEngineHost;
impl EngineHost for DefaultEngineHost {}
