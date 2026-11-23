use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::Disk;

// HealStartSuccess - holds information about a successfully started
// heal operation
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HealStartSuccess {
    #[serde(rename = "clientToken", default)]
    pub client_token: String,
    #[serde(rename = "clientAddress", default)]
    pub client_address: String,
    #[serde(rename = "startTime", default)]
    pub start_time: Timestamp,
}
