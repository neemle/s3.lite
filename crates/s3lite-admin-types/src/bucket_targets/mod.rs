#![warn(unused_must_use)]

pub(crate) mod admin_duration_ns;
mod constants;
mod service_type_impls;
mod arn;
mod bucket_targets_functions;
mod bucket_target;
mod bucket_targets;
mod target_update_type;
mod quota_type_impls;
mod bucket_quota;

pub use constants::{
    BANDWIDTH_LIMIT_UPDATE_TYPE, CONFIGURATION_UPDATE_TYPE, CREDENTIALS_UPDATE_TYPE, HARD_QUOTA,
    HEALTH_CHECK_DURATION_UPDATE_TYPE, PATH_UPDATE_TYPE, PROXY_UPDATE_TYPE, REPLICATION_SERVICE,
    SYNC_UPDATE_TYPE,
};
pub use arn::ARN;
pub use bucket_targets_functions::{get_target_update_ops, parse_arn};
pub use bucket_target::BucketTarget;
pub use bucket_targets::BucketTargets;
pub use target_update_type::TargetUpdateType;
pub use bucket_quota::BucketQuota;

use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use crate::users::{ser_go_time, str_newtype};
use crate::{Credentials, LatencyStat};

// ---------------------------------------------------------------------------------------------
// ServiceType / ARN
// ---------------------------------------------------------------------------------------------

str_newtype!(
    /// ServiceType represents service type
    ServiceType
);

// ---------------------------------------------------------------------------------------------
// Bucket quota
// ---------------------------------------------------------------------------------------------

str_newtype!(
    /// QuotaType represents bucket quota type
    QuotaType
);
