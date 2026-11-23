use std::time::Duration as StdDuration;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Netperf
// ---------------------------------------------------------------------------

/// NetperfNodeResult - stats from each server
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetperfNodeResult {
    #[serde(rename = "endpoint")]
    pub endpoint: String,
    #[serde(rename = "tx")]
    pub tx: u64,
    #[serde(rename = "rx")]
    pub rx: u64,
    #[serde(rename = "error", skip_serializing_if = "String::is_empty")]
    pub error: String,
}
