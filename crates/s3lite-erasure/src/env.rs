//! The process-wide state the erasure engine reads (hook seam, W4).
//!
//! The Go engine reads several dozen statics from inside the erasure code: the drive and operation timeouts, the
//! storage class, the node name and deployment id, the trace bus, and the bucket-metadata, versioning, object-lock,
//! lifecycle and notification services. Statics and services do not move into a library crate. Instead the engine calls
//! [`env`], and the root installs an implementation of [`EngineEnv`] once at bootstrap ([`set_env`]; the same pattern
//! as `XlStorageEnv` of `s3lite-xl-storage`).
//!
//! Before an environment is installed (library use, unit tests) every method answers with the value the static has
//! before the server starts. The environment is installed at most once; later calls are ignored.
use crate::prelude::*;
use once_cell::sync::OnceCell;
use s3lite_config::internal::config::drive;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::*;
use s3lite_types::cmd::*;

/// What the engine needs from the running server. Every method has the pre-start default documented on it.
#[async_trait::async_trait]
pub trait EngineEnv: Send + Sync + 'static {
    /// `globalDriveConfig.GetMaxTimeout()`: the per-call drive operation timeout.
    fn drive_max_timeout(&self) -> Duration {
        drive::Config::default().GetMaxTimeout()
    }
    /// Engine hook (`renameAll`): renames `src` to `dst`, creating the parent directories of `dst` below `base_dir`.
    /// The default is the plain filesystem call (a missing source is `FileNotFound`); the root installs the
    /// drive's reliable rename with its error mapping.
    fn rename_all(&self, src: &str, dst: &str, base_dir: &str) -> Result<()> {
        if let Some(parent) = std::path::Path::new(dst).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::rename(src, dst).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => anyhow::Error::new(StorageError::FileNotFound),
            _ => anyhow::Error::new(e),
        })
    }
    /// Engine hook (`healingTracker.save`): persists the healing tracker of a freshly formatted drive (and publishes
    /// it to the background heal state). The tracker store belongs to the heal service, so without an installed
    /// environment the save fails.
    async fn save_healing_tracker(&self, _ctx: &Ctx, _tracker: &mut healingTracker) -> Result<()> {
        Err(anyhow!("healing tracker store is not installed"))
    }
    /// Engine hook (`newStorageAPI`): opens the drive behind `endpoint`, the local drive (`xlStorage` plus the disk-id
    /// wrapper) or the remote one (grid storage client). The engine cannot link either adapter (sibling crates), so
    /// the root builds the drive. Without an installed environment no drive can be opened.
    fn new_storage_api(&self, endpoint: Endpoint, opts: storageOpts) -> Result<Arc<dyn StorageAPI>> {
        Err(anyhow!("storage adapters are not installed"))
    }
}

/// Options of [`EngineEnv::new_storage_api`] (`storageOpts`).
#[derive(Clone, Debug, Default)]
pub struct storageOpts {
    /// Clear the temporary area of a local drive on open.
    pub cleanUp: bool,
    /// Run the background health check of the drive.
    pub healthCheck: bool,
}

struct PreStartEnv;
impl EngineEnv for PreStartEnv {}

static ENV: OnceCell<&'static dyn EngineEnv> = OnceCell::new();
static PRE_START: PreStartEnv = PreStartEnv;

/// Installs the engine environment; returns false (and keeps the first one) when one is already installed.
pub fn set_env(env: &'static dyn EngineEnv) -> bool {
    ENV.set(env).is_ok()
}

/// The installed environment, or the pre-start defaults.
pub fn env() -> &'static dyn EngineEnv {
    match ENV.get() {
        Some(e) => *e,
        None => &PRE_START,
    }
}
