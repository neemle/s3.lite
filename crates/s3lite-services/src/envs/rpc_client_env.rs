//! Installs the environment of `s3lite-rpc-client`: the inter-node clients read the TLS flag, the internode transport,
//! the node auth token, the drive timeout, the two grid managers and the distributed-mode flag through the
//! `RpcClientEnv` hook, because statics do not move into a library crate. Called once from `init_all`; the
//! implementation is stateless and reads the live statics.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::cmd::*;
use super::lower::*;
use s3lite_rpc_client::{set_env, RpcClientEnv};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

struct RootRpcClientEnv;

impl RpcClientEnv for RootRpcClientEnv {
    fn is_tls(&self) -> bool {
        app().rt.is_tls.load(Ordering::SeqCst)
    }

    fn internode_transport(&self) -> Option<Arc<dyn crate::internal::http::RoundTripper>> {
        app().infra.internode_transport.read().clone()
    }

    fn cached_auth_token(&self) -> Box<dyn Fn() -> String + Send + Sync> {
        newCachedAuthToken()
    }

    fn drive_max_timeout(&self) -> Duration {
        app().cfg.drive_config.read().GetMaxTimeout()
    }

    fn grid(&self) -> Option<Arc<crate::internal::grid::Manager>> {
        app().infra.grid.load_full()
    }

    fn lock_grid(&self) -> Option<Arc<crate::internal::grid::Manager>> {
        app().infra.lock_grid.load_full()
    }

    fn is_dist_erasure(&self) -> bool {
        app().rt.is_dist_erasure.load(Ordering::SeqCst)
    }
}

static ROOT_RPC_CLIENT_ENV: RootRpcClientEnv = RootRpcClientEnv;

/// Hands the root's process-wide state to `s3lite-rpc-client`; false when an environment was installed before.
pub fn install_rpc_client_env() -> bool {
    set_env(&ROOT_RPC_CLIENT_ENV)
}
