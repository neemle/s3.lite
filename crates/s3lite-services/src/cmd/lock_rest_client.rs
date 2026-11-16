//! Facade over s3lite-rpc-client plus `newLockAPI`, which needs the process-wide local locker (`globalLockServer`,
//! `newLocker`) and therefore stays in the root crate.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::dsync;

pub use s3lite_rpc_client::cmd::lock_rest_client::*;
use s3lite_rpc_client::RpcClientHost;

pub fn newLockAPI(endpoint: Endpoint, rpc: &dyn RpcClientHost, lock_server: &Svc<localLocker>) -> Arc<dyn dsync::NetLocker> {
    if endpoint.IsLocal {
        // Go returns the (typed-nil in non-distributed mode) globalLockServer; Rust has no typed nil, so hand out
        // a private local locker when registerLockRESTHandlers never ran (single node, non-distributed).
        let ll = lock_server.read().clone();
        return match ll {
            Some(ll) => ll,
            None => Arc::new(newLocker()),
        };
    }
    Arc::new(newlockRESTClient(endpoint, rpc))
}
