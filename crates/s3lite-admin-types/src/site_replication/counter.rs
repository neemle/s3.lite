use serde::{Deserialize, Serialize};

/// Counter denotes the counts
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Counter {
    // Counted last 1hr
    #[serde(rename = "last1hr")]
    pub last1hr: u64,
    // Counted last 1m
    #[serde(rename = "last1m")]
    pub last1m: u64,
    // Total count
    #[serde(rename = "total")]
    pub total: u64,
}
