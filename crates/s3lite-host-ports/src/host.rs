//! `HostPorts`: what a consumer of the process facts and of the reloadable configuration is handed instead of the process
//! state (DOS-106). The composition code (and the constructors of the handler sets) build it once; after that a consumer reads
//! the facts of the node through the narrow ports of `s3lite-ports::hubs::node`, the settings through the snapshots that every
//! reload replaces, and the time and the randomness through the clock and the generator; the process state stays out of
//! its signatures.
#![warn(unused_must_use)]
use crate::access::{ConfigDirectories, ConfigStoreAccess, KmsAccess, ServerOptions, StorageTuning, TlsMaterial};
use crate::api_config::ApiConfigFields;
use s3lite_config::internal::config;
use s3lite_config::internal::config::{compress, drive, storageclass};
use s3lite_etcd::internal::config::dns;
use s3lite_ports::hubs::node::NodeFacts;
use s3lite_ports::hubs::runtime::{Clock, ConfigView, Rng};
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
    /// What time it is (the system clock in the server, a manual clock in a test bed).
    pub clock: &'a dyn Clock,
    /// Where random numbers come from.
    pub rng: &'a dyn Rng,
}

impl HostPorts<'_> {
    /// The region of the site ("" until configured).
    pub fn region(&self) -> String {
        self.site.snapshot().region()
    }
}
