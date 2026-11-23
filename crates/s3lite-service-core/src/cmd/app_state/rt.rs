//! Process-state context `rt`: Topology, listener addresses, server mode flags, TLS material, config directories (design: RuntimeInfo).
#![warn(unused_must_use)]
use crate::cmd::config_dir::{CERTS_CA_DIR, CERTS_DIR, DEFAULT_CONFIG_DIR_PATH, filepath_join};
use crate::cmd::globals::GLOBAL_SRV_DEFAULT_PORT;
use crate::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration, SiteReplicationDiagnostics};
use s3lite_bucket_types::bucket_meta_ports::BucketMetadataStore;
use s3lite_erasure::env::EngineHost;
use s3lite_host_ports::config_dir::ConfigDir;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_state::Svc;
use s3lite_types::cmd::endpoint::{EndpointServerPools, Node, ProxyEndpoint};
use s3lite_types::reloc::layout::ServerCtxt;
use s3lite_xl_storage::host::XlStorageHost;
use std::collections::HashMap;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::sync::LazyLock;
use parking_lot::RwLock as PLRwLock;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::AtomicBool;
use crate::pkg::certs;
use crate::pkg::net as xnet;
use crate::pkg::set;
use crate::internal::http as xhttp;
use crate::s3_client as s3c;

// The default directories depend on nothing but the home directory: a state built by `AppState::new()` computes its own
// (no read of any process-wide state).
fn default_certs_ca_dir() -> Arc<ConfigDir> {
    Arc::new(ConfigDir { path: filepath_join(&filepath_join(&DEFAULT_CONFIG_DIR_PATH, CERTS_DIR), CERTS_CA_DIR) })
}

fn default_certs_dir() -> Arc<ConfigDir> {
    Arc::new(ConfigDir { path: filepath_join(&DEFAULT_CONFIG_DIR_PATH, CERTS_DIR) })
}

fn default_config_dir() -> Arc<ConfigDir> {
    Arc::new(ConfigDir { path: DEFAULT_CONFIG_DIR_PATH.clone() })
}

s3lite_state::state_struct! {
    /// Topology, listener addresses, server mode flags, TLS material, config directories (design: RuntimeInfo).
    pub struct RuntimeState {
        /// Points to relative path to certs directory and is <value-of-certs-dir>/CAs
        /// Was `static globalCertsCADir`.
        pub certs_ca_dir: LazyLock<PLRwLock<Arc<ConfigDir>>> = LazyLock::new(|| PLRwLock::new(default_certs_ca_dir()));
        /// Points to current certs directory set by user with --certs-dir
        /// Was `static globalCertsDir`.
        pub certs_dir: LazyLock<PLRwLock<Arc<ConfigDir>>> = LazyLock::new(|| PLRwLock::new(default_certs_dir()));
        /// Points to current configuration directory -- deprecated, to be removed in future.
        /// Was `static globalConfigDir`.
        pub config_dir: LazyLock<PLRwLock<Arc<ConfigDir>>> = LazyLock::new(|| PLRwLock::new(default_config_dir()));
        /// Was `static defaultCertsCADir`.
        pub default_certs_ca_dir: LazyLock<Arc<ConfigDir>> = LazyLock::new(default_certs_ca_dir);
        /// Was `static defaultCertsDir`.
        pub default_certs_dir: LazyLock<Arc<ConfigDir>> = LazyLock::new(default_certs_dir);
        /// Default config, certs and CA directories.
        /// Was `static defaultConfigDir`.
        pub default_config_dir: LazyLock<Arc<ConfigDir>> = LazyLock::new(default_config_dir);
        /// Was `static defaultConfigDirWarningOnce`.
        pub default_config_dir_warning_once: std::sync::Once = std::sync::Once::new();
        /// Was `static globalDomainIPs`.
        pub domain_i_ps: LazyLock<PLRwLock<set::StringSet>> = LazyLock::new(|| PLRwLock::new(Default::default()));
        /// Was `static globalDomainNames`.
        pub domain_names: LazyLock<PLRwLock<Vec<String>>> = LazyLock::new(|| PLRwLock::new(Vec::new()));
        /// All unique drives for this deployment
        /// Was `static globalEndpoints`.
        pub endpoints: LazyLock<PLRwLock<EndpointServerPools>> = LazyLock::new(|| PLRwLock::new(Default::default()));
        /// s3.lite permanently disables inherited in-place updates.
        /// Was `static globalInplaceUpdateDisabled`.
        pub inplace_update_disabled: AtomicBool = AtomicBool::new(true);
        /// Indicates whether the running s3.lite server is a distributed setup.
        /// Was `static globalIsDistErasure`.
        pub is_dist_erasure: AtomicBool = AtomicBool::new(false);
        /// Indicates whether the running s3.lite server is an erasure-code backend.
        /// Was `static globalIsErasure`.
        pub is_erasure: AtomicBool = AtomicBool::new(false);
        /// Indicates whether the running s3.lite server is in single-drive XL mode.
        /// Was `static globalIsErasureSD`.
        pub is_erasure_sd: AtomicBool = AtomicBool::new(false);
        /// Indicates if server code should go through testing path.
        /// Was `static globalIsTesting`.
        pub is_testing: AtomicBool = AtomicBool::new(false);
        /// IsSSL indicates if the server is configured with SSL.
        /// Was `static globalIsTLS`.
        pub is_tls: AtomicBool = AtomicBool::new(false);
        /// The name of this local node, fetched from arguments
        /// Was `static globalLocalNodeName`.
        pub local_node_name: LazyLock<PLRwLock<String>> = LazyLock::new(|| PLRwLock::new(String::new()));
        /// Was `static globalLocalNodeNameHex`.
        pub local_node_name_hex: LazyLock<PLRwLock<String>> = LazyLock::new(|| PLRwLock::new(String::new()));
        /// Was `static globalNodeNamesHex`.
        pub node_names_hex: LazyLock<PLRwLock<HashMap<String, ()>>> = LazyLock::new(|| PLRwLock::new(HashMap::new()));
        /// All unique nodes for this deployment
        /// Was `static globalNodes`.
        pub nodes: LazyLock<PLRwLock<Vec<Node>>> = LazyLock::new(|| PLRwLock::new(Vec::new()));
        /// Was `static globalPublicCerts`.
        pub public_certs: LazyLock<PLRwLock<Vec<Vec<u8>>>> = LazyLock::new(|| PLRwLock::new(Vec::new()));
        /// CA root certificates, a nil value means system certs pool will be used
        /// Was `static globalRootCAs`.
        pub root_c_as: Svc<Vec<Vec<u8>>> = Svc::new();
        /// Global user opts context
        /// Was `static globalServerCtxt`.
        pub server_ctxt: LazyLock<PLRwLock<ServerCtxt>> = LazyLock::new(|| PLRwLock::new(ServerCtxt::default()));
        /// s3.lite local server address (in `host:port` format)
        /// Was `static globalSrvAddr`.
        pub srv_addr: LazyLock<PLRwLock<String>> = LazyLock::new(|| PLRwLock::new(String::new()));
        /// Holds the possible host endpoint.
        /// Was `static globalSrvEndpoint`.
        pub srv_endpoint: LazyLock<PLRwLock<String>> = LazyLock::new(|| PLRwLock::new(String::new()));
        /// Was `static globalSrvEndpointURL`.
        pub srv_endpoint_url: Svc<xnet::URL> = Svc::new();
        /// Holds the host that was passed using --address
        /// Was `static globalSrvHost`.
        pub srv_host: LazyLock<PLRwLock<String>> = LazyLock::new(|| PLRwLock::new(String::new()));
        /// s3.lite default port, can be changed through command line.
        /// Was `static globalSrvPort`.
        pub srv_port: LazyLock<PLRwLock<String>> = LazyLock::new(|| PLRwLock::new(GLOBAL_SRV_DEFAULT_PORT.to_string()));
        /// Was `static globalTCPOptions`.
        pub tcp_options: LazyLock<PLRwLock<xhttp::TCPOptions>> = LazyLock::new(|| PLRwLock::new(Default::default()));
        /// Was `static globalTLSCerts`.
        pub tls_certs: Svc<certs::Manager> = Svc::new();
        /// Deployment ID - unique per deployment
        /// Was `static globalDeploymentIDPtr`.
        pub deployment_id_ptr: arc_swap::ArcSwapOption<String> = arc_swap::ArcSwapOption::const_empty();
        /// Indicates if server was started as `--address ":0"`
        /// Was `static globalDynamicAPIPort`.
        pub dynamic_api_port: AtomicBool = AtomicBool::new(false);
        /// Is S3LITE_SYNC_BOOT set?
        /// Was `static globalEnableSyncBoot`.
        pub enable_sync_boot: AtomicBool = AtomicBool::new(false);
        /// If writes to FS backend should be O_SYNC.
        /// Was `static globalFSOSync`.
        pub fso_sync: AtomicBool = AtomicBool::new(false);
        /// Is S3LITE_CI_CD set?
        /// Was `static globalIsCICD`.
        pub is_cicd: AtomicBool = AtomicBool::new(false);
        /// Was `static globalProxyEndpoints`.
        pub proxy_endpoints: LazyLock<PLRwLock<Vec<ProxyEndpoint>>> = LazyLock::new(|| PLRwLock::new(Vec::new()));
        /// Was `static globalRootDiskThreshold`.
        pub root_disk_threshold: AtomicU64 = AtomicU64::new(0);
        /// s3.lite client
        /// Was `static globalSrvClient`.
        pub srv_client: Svc<s3c::Client> = Svc::new();
        /// s3.lite version unix timestamp
        /// Was `static globalVersionUnix`.
        pub version_unix: AtomicU64 = AtomicU64::new(0);
        /// printEndpointError state: `mutex` + `printOnce` captured by the Go closure.
        /// keyed by Endpoint.String() (Endpoint is a map key in Go).
        /// Was `static printEndpointErrorState`.
        pub print_endpoint_error_state: LazyLock<parking_lot::Mutex<HashMap<String, HashMap<String, i64>>>> = LazyLock::new(|| parking_lot::Mutex::new(HashMap::new()));
        /// The system directory name of this deployment, set once at boot from `S3LITE_SYS_DIR` (see `SysDirs`).
        pub sys_dirs_cell: std::sync::OnceLock<SysDirs> = std::sync::OnceLock::new();
        /// The prefix of internal metadata keys in `xl.meta` and between nodes, set once at boot from `S3LITE_INTERNAL_META_PREFIX`.
        pub meta_prefix_cell: std::sync::OnceLock<MetaPrefix> = std::sync::OnceLock::new();
    }
}

impl RuntimeState {
    /// Records the validated system directory name. The boot code calls it once, before the object layer is built;
    /// a second call with a different value is refused.
    pub fn set_sys_dirs(&self, sys_dirs: SysDirs) -> std::result::Result<(), SysDirs> {
        match self.sys_dirs_cell.set(sys_dirs) {
            Ok(()) => Ok(()),
            Err(rejected) if self.sys_dirs_cell.get() == Some(&rejected) => Ok(()),
            Err(rejected) => Err(rejected),
        }
    }

    /// Records the validated prefix of internal metadata keys. The boot code calls it once, before the object layer is
    /// built; a second call with a different value is refused.
    pub fn set_meta_prefix(&self, p: MetaPrefix) -> std::result::Result<(), MetaPrefix> {
        match self.meta_prefix_cell.set(p) {
            Ok(()) => Ok(()),
            Err(rejected) if self.meta_prefix_cell.get() == Some(&rejected) => Ok(()),
            Err(rejected) => Err(rejected),
        }
    }

    /// The prefix of internal metadata keys of this deployment (the s3.lite default until the boot code has set it).
    pub fn meta_prefix(&self) -> MetaPrefix {
        self.meta_prefix_cell.get().copied().unwrap_or_default()
    }

    /// The system directory name of this deployment (the standard name until the boot code has set it).
    pub fn sys_dirs(&self) -> SysDirs {
        self.sys_dirs_cell.get().cloned().unwrap_or_else(SysDirs::standard)
    }

    /// The deployment ID of this cluster (empty until the format has been read; the old `globalDeploymentID()`).
    pub fn deployment_id(&self) -> String {
        self.deployment_id_ptr.load_full().map(|p| (*p).clone()).unwrap_or_default()
    }
}

// The narrow ports of the process facts (DOS-106): consumers that are handed `&dyn NodeIdentity` & co. read these instead of
// naming the slice; the cells stay the ones the boot code and the tests write.
impl s3lite_ports::hubs::node::NodeIdentity for RuntimeState {
    fn local_node_name(&self) -> String {
        self.local_node_name.read().clone()
    }
    fn local_node_name_hex(&self) -> String {
        self.local_node_name_hex.read().clone()
    }
    fn deployment_id(&self) -> String {
        RuntimeState::deployment_id(self)
    }
    fn sys_dirs(&self) -> SysDirs {
        RuntimeState::sys_dirs(self)
    }
    fn meta_prefix(&self) -> MetaPrefix {
        RuntimeState::meta_prefix(self)
    }
}

impl s3lite_ports::hubs::node::DeploymentMode for RuntimeState {
    fn is_dist_erasure(&self) -> bool {
        self.is_dist_erasure.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn is_erasure(&self) -> bool {
        self.is_erasure.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn is_erasure_sd(&self) -> bool {
        self.is_erasure_sd.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn is_testing(&self) -> bool {
        self.is_testing.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn is_cicd(&self) -> bool {
        self.is_cicd.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl s3lite_ports::hubs::node::TransportFacts for RuntimeState {
    fn is_tls(&self) -> bool {
        self.is_tls.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn srv_port(&self) -> String {
        self.srv_port.read().clone()
    }
    fn srv_addr(&self) -> String {
        self.srv_addr.read().clone()
    }
    fn srv_endpoint(&self) -> String {
        self.srv_endpoint.read().clone()
    }
    fn srv_host(&self) -> String {
        self.srv_host.read().clone()
    }
}

impl s3lite_ports::hubs::node::ClusterTopology for RuntimeState {
    fn endpoints(&self) -> EndpointServerPools {
        self.endpoints.read().clone()
    }
    fn proxy_endpoints(&self) -> Vec<ProxyEndpoint> {
        self.proxy_endpoints.read().clone()
    }
    fn domain_names(&self) -> Vec<String> {
        self.domain_names.read().clone()
    }
    fn is_node_name_hex(&self, id: &str) -> bool {
        self.node_names_hex.read().contains_key(id)
    }
}

impl s3lite_ports::hubs::node::DeploymentRecorder for RuntimeState {
    fn record_deployment_id(&self, id: &str) {
        self.deployment_id_ptr.store(Some(Arc::new(id.to_string())));
    }
}
