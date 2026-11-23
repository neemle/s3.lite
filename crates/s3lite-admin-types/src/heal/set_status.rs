use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::Disk;

// SetStatus contains information about the heal status of a erasure set
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SetStatus {
    #[serde(rename = "id", default)]
    pub id: String,
    #[serde(rename = "pool_index", default)]
    pub pool_index: i64,
    #[serde(rename = "set_index", default)]
    pub set_index: i64,
    #[serde(rename = "heal_status", default)]
    pub heal_status: String,
    #[serde(rename = "heal_priority", default)]
    pub heal_priority: String,
    #[serde(rename = "total_objects", default)]
    pub total_objects: i64,
    #[serde(rename = "disks", default)]
    pub disks: Vec<Disk>,
}
