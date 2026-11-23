use crate::cmd::storage_datatypes::zero_u32::is_zero_u32;
use crate::domain::types::last_minute::AccElem;
use std::collections::HashMap;
use serde::{Deserialize, Serialize};

// DiskMetrics has the information about XL Storage APIs
// the number of calls of each API and the moving average of
// the duration of each API.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct DiskMetrics {
    #[serde(rename = "apiLatencies", default, skip_serializing_if = "HashMap::is_empty")]
    pub last_minute: HashMap<String, AccElem>,
    #[serde(rename = "apiCalls", default, skip_serializing_if = "HashMap::is_empty")]
    pub api_calls: HashMap<String, u64>,
    #[serde(rename = "totalWaiting", default, skip_serializing_if = "is_zero_u32")]
    pub total_waiting: u32,
    #[serde(rename = "totalErrsAvailability")]
    pub total_errors_availability: u64,
    #[serde(rename = "totalErrsTimeout")]
    pub total_errors_timeout: u64,
    #[serde(rename = "totalWrites")]
    pub total_writes: u64,
    #[serde(rename = "totalDeletes")]
    pub total_deletes: u64,
}
