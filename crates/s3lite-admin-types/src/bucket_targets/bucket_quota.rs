use crate::QuotaType;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use crate::users::{ser_go_time, str_newtype};
use crate::{Credentials, LatencyStat};

/// BucketQuota holds bucket quota restrictions
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BucketQuota {
    #[serde(rename = "quota")]
    pub quota: u64, // Deprecated Sep 2022
    #[serde(rename = "size")]
    pub size: u64, // Indicates maximum size allowed per bucket
    #[serde(rename = "rate")]
    pub rate: u64, // Indicates bandwidth rate allowed per bucket
    #[serde(rename = "requests")]
    pub requests: u64, // Indicates number of requests allowed per bucket
    #[serde(rename = "quotatype", skip_serializing_if = "QuotaType::is_empty")]
    pub type_: QuotaType,
}

impl BucketQuota {
/// IsValid returns false if quota is invalid
    /// empty quota when Quota == 0 is always true.
    pub fn is_valid(&self) -> bool {
        if self.quota > 0 {
            return self.type_.is_valid();
        }
        // Empty configs are valid.
        true
    }
}
