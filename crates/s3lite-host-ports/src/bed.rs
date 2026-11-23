//! The host bed: everything a [`HostPorts`] points at, owned by a test, with no process state behind it. A test builds one
//! (`HostBed::new()`), sets the facts and settings it needs through the public fields (`node`, the setting cells, the manual
//! clock), and hands `bed.ports()` to the code under test.
#![warn(unused_must_use)]
use crate::api_config::ApiConfigFields;
use crate::host::HostPorts;
use crate::plain::{FixedConfigDirectories, FixedConfigStore, FixedServerOptions, FixedStorageTuning, FixedTlsMaterial};
use s3lite_config::internal::config;
use s3lite_config::internal::config::{compress, drive, storageclass};
use s3lite_crypto::internal::kms;
use s3lite_etcd::internal::config::dns;
use s3lite_ports::hubs::node::FixedNodeFacts;
use s3lite_ports::hubs::runtime::{ManualClock, SeededRng, SettingCell};
use s3lite_state::Svc;
use s3lite_time::Timestamp;

/// The seed of the bed's random generator (the same sequence in every run).
pub const BED_RNG_SEED: u64 = 0x5eed_5eed;

/// What a test needs to hand `HostPorts` to the code under test.
pub struct HostBed {
    pub node: FixedNodeFacts,
    pub site: SettingCell<config::Site>,
    pub api: SettingCell<ApiConfigFields>,
    pub storage_class: SettingCell<storageclass::Config>,
    pub drive_config: SettingCell<drive::Config>,
    pub server_config: SettingCell<Option<config::Config>>,
    pub compress: SettingCell<compress::Config>,
    pub kms: Svc<kms::KMS>,
    pub tls: FixedTlsMaterial,
    pub dirs: FixedConfigDirectories,
    pub options: FixedServerOptions,
    pub etcd: FixedConfigStore,
    pub tuning: FixedStorageTuning,
    pub dns: Svc<dyn dns::Store>,
    pub clock: ManualClock,
    pub rng: SeededRng,
}

impl HostBed {
    /// A bed whose clock stands at `start` until the test advances it.
    pub fn at(start: Timestamp) -> Self {
        Self {
            node: FixedNodeFacts::default(),
            site: SettingCell::default(),
            api: SettingCell::default(),
            storage_class: SettingCell::default(),
            drive_config: SettingCell::default(),
            server_config: SettingCell::default(),
            compress: SettingCell::default(),
            kms: Svc::new(),
            tls: FixedTlsMaterial::default(),
            dirs: FixedConfigDirectories::default(),
            options: FixedServerOptions::default(),
            etcd: FixedConfigStore::default(),
            tuning: FixedStorageTuning::default(),
            dns: Svc::new(),
            clock: ManualClock::at(start),
            rng: SeededRng::new(BED_RNG_SEED),
        }
    }

    /// A bed whose clock stands at the unix epoch plus one day (any fixed instant would do).
    pub fn new() -> Self {
        Self::at(Timestamp::from_secs_nanos(86_400, 0))
    }

    /// The ports over the bed.
    pub fn ports(&self) -> HostPorts<'_> {
        HostPorts {
            node: &self.node,
            site: self.site.view_ref(),
            api: self.api.view_ref(),
            storage_class: self.storage_class.view_ref(),
            drive_config: self.drive_config.view_ref(),
            server_config: self.server_config.view_ref(),
            kms: &self.kms,
            compress: self.compress.view_ref(),
            tls: &self.tls,
            dirs: &self.dirs,
            options: &self.options,
            etcd: &self.etcd,
            tuning: &self.tuning,
            dns: &self.dns,
            clock: &self.clock,
            rng: &self.rng,
        }
    }
}

impl Default for HostBed {
    fn default() -> Self {
        Self::new()
    }
}
