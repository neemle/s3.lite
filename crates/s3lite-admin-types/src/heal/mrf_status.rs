use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::Disk;

// MRFStatus exposes MRF metrics of a server
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MRFStatus {
    #[serde(rename = "bytes_healed", default)]
    pub bytes_healed: u64,
    #[serde(rename = "items_healed", default)]
    pub items_healed: u64,
}
