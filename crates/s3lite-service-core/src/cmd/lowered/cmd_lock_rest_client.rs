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

pub(crate) fn new_lock_api(app: &'static AppState, endpoint: Endpoint, rpc: &dyn RpcClientHost, lock_server: &Svc<LocalLocker>) -> Arc<dyn dsync::NetLocker> {
    if endpoint.is_local {
        // Go returns the (typed-nil in non-distributed mode) globalLockServer; Rust has no typed nil, so hand out
        // a private local locker when registerLockRESTHandlers never ran (single node, non-distributed).
        let ll = lock_server.read().clone();
        return ll.unwrap_or_else(|| Arc::new(LocalLocker::new(app)));
    }
    Arc::new(newlock_rest_client(endpoint, rpc))
}
