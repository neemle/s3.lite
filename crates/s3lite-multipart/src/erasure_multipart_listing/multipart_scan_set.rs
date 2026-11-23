use crate::prelude::*;
use s3lite_time::Timestamp;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename = "multipartScanSet")]
pub struct MultipartScanSet {
    #[serde(rename = "pool")]
    pub pool: i64,
    #[serde(rename = "set")]
    pub set: i64,
    #[serde(rename = "drives")]
    pub drives: i64,
    #[serde(rename = "scannedDrives")]
    pub scanned_drives: i64,
    #[serde(rename = "uncoveredDrives", skip_serializing_if = "Vec::is_empty", default)]
    pub uncovered_drives: Vec<i64>,
    #[serde(rename = "candidates")]
    pub candidates: i64,
    #[serde(rename = "legacyUploads")]
    pub legacy_uploads: i64,
    #[serde(rename = "oldestLegacy", default)] // TODO(port): omitempty has no effect on time.Time in Go either
    pub oldest_legacy: Timestamp,
    #[serde(rename = "error", skip_serializing_if = "String::is_empty", default)]
    pub error: String,
}
