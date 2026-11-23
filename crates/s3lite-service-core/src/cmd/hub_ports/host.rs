//! `HostPorts`: what a consumer of the process facts and of the reloadable configuration is handed instead of the process
//! state (DOS-106). The composition code (and the constructors of the handler sets) build it once with [`HostPorts::of`];
//! after that a consumer reads the facts of the node through the narrow ports of `s3lite-ports::hubs::node` and the settings
//! through the snapshots that every reload replaces, and the process state stays out of its signatures.
#![warn(unused_must_use)]
use super::super::*;
use crate::internal::config;
use crate::internal::config::{drive, storageclass};
use crate::internal::config::dns;
use crate::internal::kms;
use s3lite_ports::hubs::node::NodeFacts;
use s3lite_ports::hubs::runtime::ConfigView;
use s3lite_state::Svc;

/// The ports of the node facts and the configuration snapshots (Copy: references to the process-long cells).
#[derive(Clone, Copy)]
pub struct HostPorts {
    /// Who the node is, how the deployment runs, how the node is reached, which drives and domains it serves.
    pub node: &'static dyn NodeFacts,
    /// The site name and region.
    pub site: &'static ConfigView<config::Site>,
    /// The API configuration (request pool, deadlines, cors, root access, ...).
    pub api: &'static ConfigView<ApiConfigFields>,
    /// The storage class (parity, inline blocks).
    pub storage_class: &'static ConfigView<storageclass::Config>,
    /// The drive configuration (the drive timeout).
    pub drive_config: &'static ConfigView<drive::Config>,
    /// The server configuration as the config applier last stored it.
    pub server_config: &'static ConfigView<Option<config::Config>>,
    /// The KMS slot (empty until the boot code installs one).
    pub kms: &'static Svc<kms::KMS>,
    /// The bucket DNS store slot (set by the config applier when federation is configured).
    pub dns: &'static Svc<dyn dns::Store>,
}

impl HostPorts {
    /// The ports over a process state (the composition root and the constructors of the handler sets).
    pub fn of(app: &'static AppState) -> Self {
        Self {
            node: &app.rt,
            site: app.cfg.site.view_ref(),
            api: app.cfg.api_config.view_ref(),
            storage_class: app.cfg.storage_class.view_ref(),
            drive_config: app.cfg.drive_config.view_ref(),
            server_config: app.cfg.server_config.view_ref(),
            kms: &app.cfg.kms,
            dns: &app.cfg.dns_config,
        }
    }

    /// The region of the site ("" until configured).
    pub fn region(&self) -> String {
        self.site.snapshot().region()
    }
}
