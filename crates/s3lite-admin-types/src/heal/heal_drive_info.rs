use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::Disk;

// only returned by disk

// HealDriveInfo - struct for an individual drive info item.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HealDriveInfo {
    #[serde(rename = "uuid", default)]
    pub uuid: String,
    #[serde(rename = "endpoint", default)]
    pub endpoint: String,
    #[serde(rename = "state", default)]
    pub state: String,
}
