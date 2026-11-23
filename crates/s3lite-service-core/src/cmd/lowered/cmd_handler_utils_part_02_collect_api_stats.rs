//! Items lowered out of `cmd/handler_utils/part_02_collect_api_stats` so that the crates form a DAG (services split, phase A).

use crate::cmd::HostPorts;

// gets host name for current node
pub fn get_host_name(runtime: HostPorts<'_>, host: &str) -> String {
    let host_name: String;
    if runtime.node.is_dist_erasure() {
        host_name = runtime.node.local_node_name();
    } else {
        host_name = host.to_string();
    }
    host_name
}
