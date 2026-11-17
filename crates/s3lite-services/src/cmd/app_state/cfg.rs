//! AppState context `cfg`: Reloadable configuration groups, KMS, DNS store, etcd client (design: ConfigHandles).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use parking_lot::Mutex as PLMutex;
use parking_lot::RwLock as PLRwLock;
use std::sync::atomic::AtomicBool;
use crate::pkg::net as xnet;
use crate::pkg::set;
use crate::internal::config;
use crate::internal::config::browser;
use crate::internal::kms;
use crate::internal::config::callhome;
use crate::internal::config::compress;
use crate::internal::config::dns;
use crate::internal::config::drive;
use crate::internal::config::storageclass;
use crate::internal::config::subnet;
use crate::internal::config::etcd;

s3lite_state::state_struct! {
    /// Reloadable configuration groups, KMS, DNS store, etcd client (design: ConfigHandles).
    pub struct ConfigState {
        /// globalServerConfig server config.
        /// Was `static globalServerConfig`.
        pub server_config: LazyLock<PLRwLock<Option<config::Config>>> = LazyLock::new(|| PLRwLock::new(None));
        /// Was `static globalServerConfigMu`.
        pub server_config_mu: PLRwLock<()> = PLRwLock::new(());
        /// globalAPIConfig controls S3 API requests throttling,
        /// healthCheck readiness deadlines and cors settings.
        /// Was `static globalAPIConfig`.
        pub api_config: LazyLock<apiConfig> = LazyLock::new(|| {
    // globalAPIConfig = apiConfig{listQuorum: "strict", rootAccess: true}
    let c = apiConfig::default();
    {
        let mut g = c.mu.write();
        g.listQuorum = "strict".to_string();
        g.rootAccess = true;
    }
    c
});
        /// globalBrowserConfig Browser user configurable settings
        /// Was `static globalBrowserConfig`.
        pub browser_config: LazyLock<PLRwLock<browser::Config>> = LazyLock::new(|| PLRwLock::new(Default::default()));
        /// This flag is set to 'true' by default
        /// Was `static globalBrowserEnabled`.
        pub browser_enabled: AtomicBool = AtomicBool::new(true);
        /// Disable redirect, default is enabled.
        /// Was `static globalBrowserRedirect`.
        pub browser_redirect: AtomicBool = AtomicBool::new(false);
        /// Custom browser redirect URL, not set by default
        /// and it is automatically deduced.
        /// Was `static globalBrowserRedirectURL`.
        pub browser_redirect_url: Svc<xnet::URL> = Svc::new();
        /// Is set to true when Bucket federation is requested
        /// and is 'true' when etcdConfig.PathPrefix is empty
        /// Was `static globalBucketFederation`.
        pub bucket_federation: AtomicBool = AtomicBool::new(false);
        /// The global callhome config
        /// Was `static globalCallhomeConfig`.
        pub callhome_config: LazyLock<PLRwLock<callhome::Config>> = LazyLock::new(|| PLRwLock::new(Default::default()));
        /// globalConfigSys server config system.
        /// Was `static globalConfigSys`.
        pub config_sys: Svc<ConfigSys> = Svc::new();
        /// The global drive config
        /// Was `static globalDriveConfig`.
        pub drive_config: LazyLock<PLRwLock<drive::Config>> = LazyLock::new(|| PLRwLock::new(Default::default()));
        /// Allocated etcd endpoint for config and bucket DNS.
        /// Was `static globalEtcdClient`.
        pub etcd_client: Svc<s3lite_etcd::EtcdClient> = Svc::new();
        /// Captures site name and region
        /// Was `static globalSite`.
        pub site: LazyLock<PLRwLock<config::Site>> = LazyLock::new(|| PLRwLock::new(Default::default()));
        /// Was `static globalStorageClass`.
        pub storage_class: LazyLock<PLRwLock<storageclass::Config>> = LazyLock::new(|| PLRwLock::new(Default::default()));
        /// The global subnet config
        /// Was `static globalSubnetConfig`.
        pub subnet_config: LazyLock<PLRwLock<subnet::Config>> = LazyLock::new(|| PLRwLock::new(Default::default()));
        /// Auto-Encryption, if enabled, turns any non-SSE-C request
        /// into an SSE-S3 request. If enabled a valid, non-empty KMS
        /// configuration must be present.
        /// Was `static globalAutoEncryption`.
        pub auto_encryption: AtomicBool = AtomicBool::new(false);
        /// Was `static globalCompressConfig`.
        pub compress_config: LazyLock<PLRwLock<compress::Config>> = LazyLock::new(|| PLRwLock::new(Default::default()));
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
