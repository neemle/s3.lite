//! madmin-go shim: config constants (config-commands / constants)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::prelude::*;
use chrono::{DateTime, Utc};

// The constants, SubSystems, SanitizeValue and HasSpace live in s3lite-config.
pub use s3lite_config::consts::*;

// ConfigHistoryEntry - captures a single history entry of the server config.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConfigHistoryEntry {
    #[serde(rename = "restoreId", default)]
    pub RestoreID: String,
    #[serde(rename = "createTime", default)]
    pub CreateTime: Timestamp,
    #[serde(rename = "data", default)]
    pub Data: String,
}

// CreateTimeFormatted returns the creation time formatted like Go's Time.Format(http.TimeFormat)-ish RFC3339.
impl ConfigHistoryEntry {
    pub fn CreateTimeString(&self) -> String {
        self.CreateTime.to_rfc3339()
    }
}
