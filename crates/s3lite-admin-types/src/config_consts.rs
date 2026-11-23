//! madmin-go shim: config constants (config-commands / constants)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use base64::Engine as _;

// The constants, SubSystems, SanitizeValue and HasSpace live in s3lite-config.
pub use s3lite_config::consts::*;

// ConfigHistoryEntry - captures a single history entry of the server config.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConfigHistoryEntry {
    #[serde(rename = "restoreId", default)]
    pub restore_id: String,
    #[serde(rename = "createTime", default)]
    pub create_time: Timestamp,
    #[serde(rename = "data", default)]
    pub data: String,
}

// CreateTimeFormatted returns the creation time formatted like Go's Time.Format(http.TimeFormat)-ish RFC3339.
