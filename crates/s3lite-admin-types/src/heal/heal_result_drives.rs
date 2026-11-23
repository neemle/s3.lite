use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::Disk;
use crate::heal::heal_drive_info::HealDriveInfo;

// HealResultDrives holds the before/after drive lists of a HealResultItem.
// (anonymous struct in Go)
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HealResultDrives {
    #[serde(rename = "drives", default)]
    pub drives: Vec<HealDriveInfo>,
}
