//! `HostPorts` lives in `s3lite-host-ports` (below the engine crates); this crate builds it over its owner cells
//! ([`host_ports_over`], [`AppState::host_ports`]) and re-exports the names that the stems of the core use without a path.
#![warn(unused_must_use)]
use crate::cmd::app_state::AppState;
use crate::cmd::app_state::host_cells::HostCells;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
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

/// The ports over the owner cells (the cells are the one place that names the process state); a free function because
/// `HostPorts` belongs to `s3lite-host-ports` (an inherent impl of a foreign type is not allowed).
pub fn host_ports_over(cells: &HostCells) -> HostPorts<'_> {
    HostPorts {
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

impl AppState {
    /// The ports of the node this process state was built over (the cells live as long as the process).
    pub fn host_ports(&self) -> HostPorts<'static> {
        host_ports_over(self.cells)
    }
}
