use crate::ServiceType;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use crate::users::{ser_go_time, str_newtype};
use crate::{Credentials, LatencyStat};
use crate::bucket_targets::constants::REPLICATION_SERVICE;

impl ServiceType {
/// IsValid returns true if ARN type represents replication
    pub fn is_valid(&self) -> bool {
        *self == REPLICATION_SERVICE
    }
}
