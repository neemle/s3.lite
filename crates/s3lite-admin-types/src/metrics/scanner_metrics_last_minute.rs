use crate::metrics::sorted;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::TimedAction;

// ScannerMetricsLastMinute holds last minute scanner stats.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScannerMetricsLastMinute {
    #[serde(rename = "actions", default, skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted")]
    pub actions: HashMap<String, TimedAction>,
    #[serde(rename = "ilm", default, skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted")]
    pub ilm: HashMap<String, TimedAction>,
}
