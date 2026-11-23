use crate::QuotaType;
use crate::ServiceType;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use crate::users::{ser_go_time, str_newtype};
use crate::{Credentials, LatencyStat};
use crate::bucket_targets::target_update_type::TargetUpdateType;

/// ReplicationService specifies replication service
pub const REPLICATION_SERVICE: ServiceType = ServiceType::from_static("replication");

/// ConfigurationUpdateType (placeholder for "no specific op")
pub const CONFIGURATION_UPDATE_TYPE: TargetUpdateType = TargetUpdateType("");

pub const CREDENTIALS_UPDATE_TYPE: TargetUpdateType = TargetUpdateType("creds");

pub const SYNC_UPDATE_TYPE: TargetUpdateType = TargetUpdateType("sync");

pub const PROXY_UPDATE_TYPE: TargetUpdateType = TargetUpdateType("proxy");

pub const BANDWIDTH_LIMIT_UPDATE_TYPE: TargetUpdateType = TargetUpdateType("bandwidth");

pub const HEALTH_CHECK_DURATION_UPDATE_TYPE: TargetUpdateType = TargetUpdateType("healthcheck");

pub const PATH_UPDATE_TYPE: TargetUpdateType = TargetUpdateType("path");

/// HardQuota specifies a hard quota of usage for bucket
pub const HARD_QUOTA: QuotaType = QuotaType::from_static("hard");
