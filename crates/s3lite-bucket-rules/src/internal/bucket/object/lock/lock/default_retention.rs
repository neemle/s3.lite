use crate::internal::bucket::object::lock::lock::ntp_clock::*;
use s3lite_time::Timestamp;
use crate::internal::bucket::object::lock::lock::utc_now_ntp;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::sync::LazyLock;
use crate::internal::{amztime, logger};
use crate::domain::kernel::global_context::GLOBAL_CONTEXT;
use std::collections::HashMap;
use chrono::Utc;
use crate::internal::bucket::object::lock::lock::ntp_clock::utc_now_ntp;
use crate::internal::bucket::object::lock::lock::constants::{MAXIMUM_RETENTION_DAYS, MAXIMUM_RETENTION_YEARS};
use crate::internal::bucket::object::lock::lock::ret_mode::RetMode;

/// DefaultRetention - default retention configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "DefaultRetention")]
pub struct DefaultRetention {
    #[serde(rename = "Mode", default)]
    pub mode: RetMode,
    #[serde(rename = "Days", default, skip_serializing_if = "Option::is_none")]
    pub days: Option<u64>,
    #[serde(rename = "Years", default, skip_serializing_if = "Option::is_none")]
    pub years: Option<u64>,
}

impl DefaultRetention {
pub(super) fn validate(&self) -> Result<()> {
        if !self.mode.valid() {
            return Err(anyhow!("unknown retention mode {}", self.mode));
        }
        match (self.days, self.years) {
            (None, None) => Err(anyhow!("either Days or Years must be specified")),
            (Some(_), Some(_)) => Err(anyhow!("either Days or Years must be specified, not both")),
            (Some(0), None) => Err(anyhow!("Default retention period must be a positive integer value for 'Days'")),
            (Some(days), None) if days > MAXIMUM_RETENTION_DAYS => {
                Err(anyhow!("Default retention period too large for 'Days' {}", days))
            }
            (None, Some(0)) => Err(anyhow!("Default retention period must be a positive integer value for 'Years'")),
            (None, Some(years)) if years > MAXIMUM_RETENTION_YEARS => {
                Err(anyhow!("Default retention period too large for 'Years' {}", years))
            }
            _ => Ok(()),
        }
    }
}
