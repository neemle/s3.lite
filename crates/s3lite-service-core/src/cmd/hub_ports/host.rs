//! `HostPorts` lives in `s3lite-host-ports` (below the engine crates); this crate adds the two constructors over its owner cells
//! (an inherent impl of a foreign type is not allowed: they are the methods of [`HostPortsOverCells`]) and re-exports the
//! names that the stems of the core use without a path.
#![warn(unused_must_use)]
use super::super::*;
pub use s3lite_host_ports::{
    ApiBackgroundSettings, ApiConfigFields, ApiConfigHandle, ApiRequestLimits, ApiStorageSettings, BED_RNG_SEED, ConfigDir, ConfigDirectories,
    ConfigStoreAccess, FixedConfigDirectories, FixedConfigStore, FixedServerOptions, FixedStorageTuning, FixedTlsMaterial, HostBed, HostPorts,
    KmsAccess, LARGE_WORKER_COUNT, ReplicationPoolOpts, RequestsPool, ServerOptions, StorageTuning, ThreadRng, TlsMaterial, WORKER_MAX_LIMIT,
};
use s3lite_ports::hubs::runtime::SystemClock;

/// The system clock every process-long `HostPorts` points at.
static SYSTEM_CLOCK: SystemClock = SystemClock;
/// The thread-local generator every process-long `HostPorts` points at.
static THREAD_RNG: ThreadRng = ThreadRng;

/// The constructors of the ports over the owner cells (the cells are the one place that names the process state).
pub trait HostPortsOverCells<'a>: Sized {
    /// The ports over the owner cells.
    fn over(cells: &'a HostCells) -> Self;
}

impl<'a> HostPortsOverCells<'a> for HostPorts<'a> {
    fn over(cells: &'a HostCells) -> Self {
        Self {
            node: &cells.rt,
            site: cells.cfg.site.view_ref(),
            api: cells.cfg.api_config.view_ref(),
            storage_class: cells.cfg.storage_class.view_ref(),
            drive_config: cells.cfg.drive_config.view_ref(),
            server_config: cells.cfg.server_config.view_ref(),
            kms: &cells.cfg.kms,
            compress: cells.cfg.compress_config.view_ref(),
            tls: &cells.rt,
            dirs: &cells.rt,
            options: &cells.rt,
            etcd: &cells.cfg,
            tuning: &cells.rt,
            dns: &cells.cfg.dns_config,
            clock: &SYSTEM_CLOCK,
            rng: &THREAD_RNG,
        }
    }
}

impl AppState {
    /// The ports of the node this process state was built over (the cells live as long as the process).
    pub fn host_ports(&self) -> HostPorts<'static> {
        HostPorts::over(self.cells)
    }
}
