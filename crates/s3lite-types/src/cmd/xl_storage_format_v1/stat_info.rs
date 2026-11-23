use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};

/// StatInfo - carries stat information of the object.
// Go's json.Unmarshal leaves a missing key at its zero value (older xl.json files lack some keys)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StatInfo {
    #[serde(rename = "size")]
    pub size: i64, // Size of the object `xl.meta`.
    #[serde(rename = "modTime")]
    pub mod_time: Timestamp, // ModTime of the object `xl.meta`.
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "dir")]
    pub dir: bool,
    #[serde(rename = "mode")]
    pub mode: u32,
}
