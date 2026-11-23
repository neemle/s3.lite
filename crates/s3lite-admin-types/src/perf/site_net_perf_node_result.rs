use crate::info::dur_ns;
use std::time::Duration as StdDuration;
use serde::{Deserialize, Serialize};

/// SiteNetPerfNodeResult - stats from each server (site replication netperf)
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SiteNetPerfNodeResult {
    #[serde(rename = "endpoint")]
    pub endpoint: String,
    #[serde(rename = "tx")]
    pub tx: u64, // transfer rate in bytes
    #[serde(rename = "txTotalDuration", with = "dur_ns")]
    pub tx_total_duration: StdDuration, // time duration in ns
    #[serde(rename = "rx")]
    pub rx: u64, // received rate in bytes
    #[serde(rename = "rxTotalDuration", with = "dur_ns")]
    pub rx_total_duration: StdDuration, // time duration in ns
    #[serde(rename = "totalConn")]
    pub total_conn: u64,
    #[serde(rename = "error", skip_serializing_if = "String::is_empty")]
    pub error: String,
}
