//! Process-state context `cfg`: Reloadable configuration groups, KMS, DNS store, etcd client (design: ConfigHandles).
#![warn(unused_must_use)]
use super::super::*;
use std::sync::LazyLock;
use s3lite_ports::hubs::runtime::SettingCell;
use parking_lot::Mutex as PLMutex;
use parking_lot::RwLock as PLRwLock;
use std::sync::atomic::AtomicBool;
use crate::internal::config;
use crate::internal::kms;
use crate::internal::config::compress;
use crate::internal::config::dns;
use crate::internal::config::drive;
use crate::internal::config::storageclass;

s3lite_state::state_struct! {
    /// Reloadable configuration groups, KMS, DNS store, etcd client (design: ConfigHandles).
    pub struct ConfigState {
        /// globalServerConfig server config.
        /// Was `static globalServerConfig`.
        pub server_config: SettingCell<Option<config::Config>> = SettingCell::new(Default::default);
        /// Was `static globalServerConfigMu`.
        pub server_config_mu: PLRwLock<()> = PLRwLock::new(());
        /// globalAPIConfig controls S3 API requests throttling,
        /// healthCheck readiness deadlines and cors settings.
        /// Was `static globalAPIConfig`.
        pub api_config: LazyLock<ApiConfig> = LazyLock::new(|| {
    // globalAPIConfig = apiConfig{listQuorum: "strict", rootAccess: true}
    let c = ApiConfig::default();
    {
        let mut g = c.mu.write();
        g.list_quorum = "strict".to_string();
        g.root_access = true;
        // the snapshot that the views read starts with the same values as the fields behind the lock
        c.published.publish(g.clone());
    }
    c
});
        /// Is set to true when Bucket federation is requested
        /// and is 'true' when etcdConfig.PathPrefix is empty
        /// Was `static globalBucketFederation`.
        pub bucket_federation: AtomicBool = AtomicBool::new(false);
        /// globalConfigSys server config system.
        /// Was `static globalConfigSys`.
        pub config_sys: Svc<ConfigSys> = Svc::new();
        /// The global drive config
        /// Was `static globalDriveConfig`.
        pub drive_config: SettingCell<drive::Config> = SettingCell::new(Default::default);
        /// Allocated etcd endpoint for config and bucket DNS.
        /// Was `static globalEtcdClient`.
        pub etcd_client: Svc<s3lite_etcd::EtcdClient> = Svc::new();
        /// Captures site name and region
        /// Was `static globalSite`.
        pub site: SettingCell<config::Site> = SettingCell::new(Default::default);
        /// Was `static globalStorageClass`.
        pub storage_class: SettingCell<storageclass::Config> = SettingCell::new(Default::default);
        /// Auto-Encryption, if enabled, turns any non-SSE-C request
        /// into an SSE-S3 request. If enabled a valid, non-empty KMS
        /// configuration must be present.
        /// Was `static globalAutoEncryption`.
        pub auto_encryption: AtomicBool = AtomicBool::new(false);
        /// Was `static globalCompressConfig`.
        pub compress_config: SettingCell<compress::Config> = SettingCell::new(Default::default);
        /// Is compression enabled?
        /// Was `static globalCompressConfigMu`.
        pub compress_config_mu: PLMutex<()> = PLMutex::new(());
        /// Allocated DNS config wrapper over etcd client.
        /// Was `static globalDNSConfig`.
        pub dns_config: Svc<dyn dns::Store> = Svc::new();
        /// GlobalKMS initialized KMS configuration
        /// Was `static GlobalKMS`.
        pub kms: Svc<kms::KMS> = Svc::new();
    }
}
