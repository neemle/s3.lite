use std::time::Duration as StdDuration;
use serde::{Deserialize, Serialize};
use crate::perf::SiteNetPerfNodeResult;

/// SiteNetPerfResult - aggregate results from all servers (site replication netperf)
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SiteNetPerfResult {
    #[serde(rename = "nodeResults")]
    pub node_results: Vec<SiteNetPerfNodeResult>,
}
