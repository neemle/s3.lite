//! `HostPorts`: what a consumer of the process facts and of the reloadable configuration is handed instead of the process
//! state (DOS-106). The composition code (and the constructors of the handler sets) build it once with [`HostPorts::of`];
//! after that a consumer reads the facts of the node through the narrow ports of `s3lite-ports::hubs::node` and the settings
//! through the snapshots that every reload replaces, and the process state stays out of its signatures.
#![warn(unused_must_use)]
use super::super::*;
use crate::internal::config;
use crate::internal::config::{compress, drive, storageclass};
use crate::internal::config::dns;
use s3lite_ports::hubs::node::NodeFacts;
use s3lite_ports::hubs::runtime::ConfigView;
use s3lite_state::Svc;

/// The ports of the node facts and the configuration snapshots (Copy: references to the process-long cells).
#[derive(Clone, Copy)]
pub struct HostPorts<'a> {
    /// Who the node is, how the deployment runs, how the node is reached, which drives and domains it serves.
    pub node: &'a dyn NodeFacts,
    /// The site name and region.
    pub site: &'a ConfigView<config::Site>,
    /// The API configuration (request pool, deadlines, cors, root access, ...).
    pub api: &'a ConfigView<ApiConfigFields>,
    /// The storage class (parity, inline blocks).
    pub storage_class: &'a ConfigView<storageclass::Config>,
    /// The drive configuration (the drive timeout).
    pub drive_config: &'a ConfigView<drive::Config>,
    /// The server configuration as the config applier last stored it.
    pub server_config: &'a ConfigView<Option<config::Config>>,
    /// The KMS (none until the boot code installs one).
    pub kms: &'a dyn KmsAccess,
    /// The compression configuration.
    pub compress: &'a ConfigView<compress::Config>,
    /// The certificates the server presents and trusts.
    pub tls: &'a dyn TlsMaterial,
    /// The directories of the configuration and the certificates.
    pub dirs: &'a dyn ConfigDirectories,
    /// The listener options and the command line the server was started with.
    pub options: &'a dyn ServerOptions,
    /// The etcd client and the flags of the configuration store.
    pub etcd: &'a dyn ConfigStoreAccess,
    /// The tuning of the drives (build version, O_SYNC, root disk threshold).
    pub tuning: &'a dyn StorageTuning,
    /// The bucket DNS store slot (set by the config applier when federation is configured).
    pub dns: &'a Svc<dyn dns::Store>,
}

impl<'a> HostPorts<'a> {
    /// The ports over the owner cells.
    pub fn over(cells: &'a HostCells) -> Self {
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
        }
    }

    /// The region of the site ("" until configured).
    pub fn region(&self) -> String {
        self.site.snapshot().region()
    }
}

impl HostPorts<'static> {
    /// The ports of the node a process state was built over (the cells live as long as the process).
    pub fn of(app: &AppState) -> Self {
        Self::over(app.cells)
    }
}
