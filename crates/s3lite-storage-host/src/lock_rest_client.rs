//! Facade over s3lite-rpc-client plus `newLockAPI`, which needs the process-wide local locker (`globalLockServer`,
//! `newLocker`) and therefore stays in the root crate.
#![warn(unused_must_use)]
use s3lite_service_core::cmd::AppState;
use std::sync::Arc;
use s3lite_types::cmd::Endpoint;
use s3lite_service_core::cmd::LocalLocker;
use s3lite_rpc_client::cmd::newlock_rest_client;
use s3lite_dsync;

use s3lite_rpc_client::RpcClientHost;

pub fn new_lock_api(app: &'static AppState, endpoint: Endpoint, rpc: &dyn RpcClientHost, lock_server: &Svc<LocalLocker>) -> Arc<dyn dsync::NetLocker> {
    if endpoint.is_local {
        // Go returns the (typed-nil in non-distributed mode) globalLockServer; Rust has no typed nil, so hand out
        // a private local locker when registerLockRESTHandlers never ran (single node, non-distributed).
        let ll = lock_server.read().clone();
        return ll.unwrap_or_else(|| Arc::new(LocalLocker::new(app)));
    }
    Arc::new(newlock_rest_client(endpoint, rpc))
}
