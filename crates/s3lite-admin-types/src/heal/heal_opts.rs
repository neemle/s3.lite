use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::Disk;
use crate::heal::heal_scan_mode::HealScanMode;
use crate::heal::constants::{HEAL_DEEP_SCAN, HEAL_NORMAL_SCAN};

// HealOpts - collection of options for a heal sequence
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HealOpts {
    #[serde(rename = "recursive", default)]
    pub recursive: bool,
    #[serde(rename = "dryRun", default)]
    pub dry_run: bool,
    #[serde(rename = "remove", default)]
    pub remove: bool,
    #[serde(rename = "recreate", default)]
    pub recreate: bool, // Rewrite all resources
    #[serde(rename = "scanMode", default)]
    pub scan_mode: HealScanMode,
    #[serde(rename = "updateParity", default)]
    pub update_parity: bool, // Update parity
    #[serde(rename = "nolock", default)]
    pub no_lock: bool,
    #[serde(rename = "pool", default, skip_serializing_if = "Option::is_none")]
    pub pool: Option<i64>,
    #[serde(rename = "set", default, skip_serializing_if = "Option::is_none")]
    pub set: Option<i64>,
}

// Equal returns true if no is same as h.
impl HealOpts {
pub fn equal(&self, no: &HealOpts) -> bool {
        if self.recursive != no.recursive {
            return false;
        }
        if self.dry_run != no.dry_run {
            return false;
        }
        if self.remove != no.remove {
            return false;
        }
        self.scan_mode == no.scan_mode
    }

// Validate - validates the heal options
    pub fn ensure_valid(&self) -> Result<()> {
        if self.scan_mode != HEAL_NORMAL_SCAN && self.scan_mode != HEAL_DEEP_SCAN {
            return Err(anyhow!("invalid scan mode"));
        }
        Ok(())
    }
}
