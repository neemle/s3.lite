use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

/// ReplMRFStats - replication.ReplMRFStats: current backlog entries in the last 5 minutes
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReplMRFStats {
    #[serde(rename = "failedCount_last5min")]
    pub last_failed_count: u64,
    // Count of unreplicated entries that were dropped after MRF retry limit reached since cluster start.
    #[serde(rename = "droppedCount_since_uptime")]
    pub total_dropped_count: u64,
    // Bytes of unreplicated entries that were dropped after MRF retry limit reached since cluster start.
    #[serde(rename = "droppedBytes_since_uptime")]
    pub total_dropped_bytes: u64,
}
