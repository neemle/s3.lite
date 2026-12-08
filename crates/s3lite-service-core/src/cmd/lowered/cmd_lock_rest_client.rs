//! Items lowered out of `cmd/lock_rest_client` so that the crates form a DAG (services split, phase A).

use s3lite_dsync as dsync;
use s3lite_state::Svc;
use crate::cmd::AppState;
use std::sync::Arc;
use s3lite_types::cmd::Endpoint;
use crate::cmd::LocalLocker;
use s3lite_rpc_client::cmd::newlock_rest_client;
use s3lite_dsync;
use s3lite_rpc_client::RpcClientHost;

pub fn new_lock_api(app: &'static AppState, endpoint: Endpoint, rpc: &dyn RpcClientHost, lock_server: &Svc<LocalLocker>) -> Arc<dyn dsync::NetLocker> {
    if endpoint.is_local {
        // The reference returns the (typed-nil in non-distributed mode) globalLockServer; Rust has no typed nil,
        // so hand out a private local locker when registerLockRESTHandlers never ran (single node,
        // non-distributed).
        let ll = lock_server.read().clone();
        return ll.unwrap_or_else(|| Arc::new(new_local_locker(app)));
    }
    Arc::new(newlock_rest_client(endpoint, rpc))
}

/// A lock table that names itself after the local endpoint of the process state (what `String()` of the reference locker
/// answers).
pub fn new_local_locker(app: &'static AppState) -> LocalLocker {
    let name = move || crate::envs::types_env::with_endpoint_ctx(&app.life, &app.cells.rt, |server| app.host_ports().node.endpoints().localhost(server));
    LocalLocker::new(app.host_ports(), Box::new(name))
}

#[cfg(test)]
#[path = "cmd_lock_rest_client_tests.rs"]
mod cmd_lock_rest_client_tests;
