//! The host of the inter-node clients of `s3lite-rpc-client` (`RpcClientHost`): reads the TLS flag, the internode
//! transport, the node auth token, the drive timeout, the two grid managers and the distributed-mode flag from the
//! state it was built over on every call (the state is set late in the boot sequence and the drive config is
//! reloadable), so one value serves every client. The clients keep the host they are built with; nothing is installed
//! process-wide. Composition code passes [`rpcHostOf`]; tests build their own host.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_rpc_client::RpcClientHost;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// The host of the running server.
pub struct RootRpcClientHost {
    app: &'static AppState,
}

impl RootRpcClientHost {
    /// The host over a process state.
    pub fn new(app: &'static AppState) -> Self {
        Self { app }
    }
}

impl RpcClientHost for RootRpcClientHost {
    fn is_tls(&self) -> bool {
        self.app.rt.is_tls.load(Ordering::SeqCst)
    }

    fn internode_transport(&self) -> Option<Arc<dyn crate::internal::http::RoundTripper>> {
        self.app.infra.internode_transport.read().clone()
    }

    fn cached_auth_token(&self) -> Box<dyn Fn() -> String + Send + Sync> {
        newCachedAuthToken()
    }

    fn meta_prefix(&self) -> MetaPrefix {
        self.app.rt.meta_prefix()
    }

    fn drive_max_timeout(&self) -> Duration {
        self.app.cfg.drive_config.read().GetMaxTimeout()
    }

    fn grid(&self) -> Option<Arc<crate::internal::grid::Manager>> {
        self.app.infra.grid.load_full()
    }

    fn lock_grid(&self) -> Option<Arc<crate::internal::grid::Manager>> {
        self.app.infra.lock_grid.load_full()
    }

    fn is_dist_erasure(&self) -> bool {
        self.app.rt.is_dist_erasure.load(Ordering::SeqCst)
    }

    fn srv_port(&self) -> String {
        self.app.rt.srv_port.read().clone()
    }
}

/// The host of the inter-node clients of the running server over a process state.
pub fn rpcHostOf(app: &'static AppState) -> Arc<dyn RpcClientHost> {
    Arc::new(RootRpcClientHost::new(app))
}

/// The host of the inter-node clients over the process state (the legacy accessor of step C).
pub fn rootRpcHost() -> Arc<dyn RpcClientHost> {
    rpcHostOf(app())
}
