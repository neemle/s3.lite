//! Items lowered out of `cmd/handler_utils/part_02_collect_api_stats` so that the crates form a DAG (services split, phase A).

use std::sync::atomic::Ordering;
use s3lite_ctx::Ctx;
use crate::internal::http as xhttp;
use crate::internal::logger;
use s3lite_kernel::domain::kernel::net as xnet;

// gets host name for current node
pub fn get_host_name(runtime: &RuntimeState, host: &str) -> String {
    let host_name: String;
    if runtime.is_dist_erasure.load(Ordering::SeqCst) {
        host_name = runtime.local_node_name.read().clone();
    } else {
        host_name = host.to_string();
    }
    host_name
}
