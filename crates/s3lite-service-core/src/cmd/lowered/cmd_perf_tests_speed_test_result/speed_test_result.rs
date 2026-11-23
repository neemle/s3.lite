use s3lite_admin_types as admin_types;
use serde::{Deserialize, Serialize};

// SpeedTestResult return value of the speedtest function
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SpeedTestResult {
    #[serde(rename = "Endpoint")]
    pub endpoint: String,
    #[serde(rename = "Uploads")]
    pub uploads: u64,
    #[serde(rename = "Downloads")]
    pub downloads: u64,
    #[serde(rename = "UploadTimes")]
    pub upload_times: admin_types::TimeDurations,
    #[serde(rename = "DownloadTimes")]
    pub download_times: admin_types::TimeDurations,
    #[serde(rename = "DownloadTTFB")]
    pub download_ttfb: admin_types::TimeDurations,
    #[serde(rename = "Error")]
    pub error: String,
}
