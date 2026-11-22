//! Items lowered out of `cmd/handler_utils/part_02_collect_api_stats` so that the crates form a DAG (services split, phase A).

use crate::cmd::RuntimeState;
use std::sync::atomic::Ordering;

// gets host name for current node
pub(crate) fn get_host_name(runtime: &RuntimeState, host: &str) -> String {
    let host_name: String;
    if runtime.is_dist_erasure.load(Ordering::SeqCst) {
        host_name = runtime.local_node_name.read().clone();
    } else {
        host_name = host.to_string();
    }
    host_name
}
