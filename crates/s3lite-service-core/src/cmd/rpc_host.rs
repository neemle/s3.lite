//! The host of the inter-node clients of `s3lite-rpc-client` (`RpcClientHost`): reads the TLS flag, the internode
//! transport, the node auth token, the drive timeout, the two grid managers and the distributed-mode flag from the
//! state it was built over on every call (the state is set late in the boot sequence and the drive config is
//! reloadable), so one value serves every client. The clients keep the host they are built with; nothing is installed
//! process-wide. Composition code passes [`rpcHostOf`]; tests build their own host.
#![warn(unused_must_use)]
use crate::cmd::app_state::AppState;
use crate::cmd::request_auth_types::new_cached_auth_token;
use s3lite_grid::internal::grid;
use s3lite_host_ports::host::HostPorts;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_rpc_client::env::internode_transport;
use s3lite_xl_storage::host::XlStorageHost;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_rpc_client::RpcClientHost;
use std::time::Duration;

/// The host of the running server.
pub struct RootRpcClientHost {
    app: &'static AppState,

    host: HostPorts<'static>,
}

impl RootRpcClientHost {
    /// The host over a process state.
    pub fn new(app: &'static AppState) -> Self {
        Self { app, host: app.host_ports() }
    }
}

impl RpcClientHost for RootRpcClientHost {
    fn is_tls(&self) -> bool {
        self.host.node.is_tls()
    }

    fn internode_transport(&self) -> Option<Arc<dyn crate::internal::http::RoundTripper>> {
        self.app.infra.internode_transport.read().clone()
    }

    fn cached_auth_token(&self) -> Box<dyn Fn() -> String + Send + Sync> {
        new_cached_auth_token(&self.app.iam)
    }

    fn meta_prefix(&self) -> MetaPrefix {
        self.host.node.meta_prefix()
    }

    fn drive_max_timeout(&self) -> Duration {
        self.host.drive_config.snapshot().get_max_timeout()
    }

    fn grid(&self) -> Option<Arc<crate::internal::grid::Manager>> {
        self.app.infra.grid.load_full()
    }

    fn lock_grid(&self) -> Option<Arc<crate::internal::grid::Manager>> {
        self.app.infra.lock_grid.load_full()
    }

    fn is_dist_erasure(&self) -> bool {
        self.host.node.is_dist_erasure()
    }

    fn srv_port(&self) -> String {
        self.host.node.srv_port()
    }
}

/// The host of the inter-node clients of the running server over a process state.
pub fn rpc_host_of(app: &'static AppState) -> Arc<dyn RpcClientHost> {
    Arc::new(RootRpcClientHost::new(app))
}
