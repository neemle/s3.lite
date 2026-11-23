use std::time::Duration as StdDuration;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Drive speedtest
// ---------------------------------------------------------------------------

/// DriveSpeedTestOpts provide configurable options for drive speedtest
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DriveSpeedTestOpts {
    #[serde(rename = "Serial")]
    pub serial: bool, // Run speed tests one drive at a time
    #[serde(rename = "BlockSize")]
    pub block_size: u64, // BlockSize for read/write (default 4MiB)
    #[serde(rename = "FileSize")]
    pub file_size: u64, // Total fileSize to write and read (default 1GiB)
}
