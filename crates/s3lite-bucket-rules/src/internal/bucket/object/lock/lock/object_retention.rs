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
use crate::internal::bucket::object::lock::lock::ret_mode::RetMode;
use crate::internal::bucket::object::lock::lock::retention_date::RetentionDate;

/// ObjectRetention specified in
/// https://docs.aws.amazon.com/AmazonS3/latest/API/API_PutObjectRetention.html
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "Retention")]
pub struct ObjectRetention {
    #[serde(rename = "@xmlns", default, skip_serializing_if = "String::is_empty")]
    pub xmlns: String,
    #[serde(rename = "Mode", default, skip_serializing_if = "is_empty_mode")]
    pub mode: RetMode,
    #[serde(rename = "RetainUntilDate", default)]
    pub retain_until_date: RetentionDate,
}

impl std::fmt::Display for ObjectRetention {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Mode: {}, RetainUntilDate: {:?}", self.mode, self.retain_until_date.time)
    }
}
