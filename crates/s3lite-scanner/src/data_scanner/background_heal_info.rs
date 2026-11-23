use s3lite_admin_types as admin_types;
use serde::{Deserialize, Serialize};
use s3lite_time::Timestamp;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "backgroundHealInfo")]
pub(crate) struct BackgroundHealInfo {
    #[serde(rename = "bitrotStartTime", default)]
    pub bitrot_start_time: Timestamp,
    #[serde(rename = "bitrotStartCycle", default)]
    pub bitrot_start_cycle: u64,
    #[serde(rename = "currentScanMode", default)]
    pub current_scan_mode: admin_types::HealScanMode,
}
