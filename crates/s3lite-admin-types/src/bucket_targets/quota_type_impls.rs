use crate::QuotaType;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use crate::users::{ser_go_time, str_newtype};
use crate::{Credentials, LatencyStat};
use crate::bucket_targets::constants::HARD_QUOTA;

impl QuotaType {
/// IsValid returns true if quota type is one of Hard
    pub fn is_valid(&self) -> bool {
        *self == HARD_QUOTA
    }
}
