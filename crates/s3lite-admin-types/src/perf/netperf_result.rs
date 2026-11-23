use std::time::Duration as StdDuration;
use serde::{Deserialize, Serialize};
use crate::perf::netperf_node_result::NetperfNodeResult;

/// NetperfResult - aggregate results from all servers
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetperfResult {
    #[serde(rename = "nodeResults")]
    pub node_results: Vec<NetperfNodeResult>,
}
