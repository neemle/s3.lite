use crate::metrics::sorted;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::TimedAction;

// DiskMetricLastMinute holds last minute disk operation stats.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskMetricLastMinute {
    #[serde(rename = "operations", default, skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted")]
    pub operations: HashMap<String, TimedAction>,
}
