use crate::ServiceType;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use crate::users::{ser_go_time, str_newtype};
use crate::{Credentials, LatencyStat};
use crate::bucket_targets::constants::{BANDWIDTH_LIMIT_UPDATE_TYPE, CREDENTIALS_UPDATE_TYPE, HEALTH_CHECK_DURATION_UPDATE_TYPE, PATH_UPDATE_TYPE, PROXY_UPDATE_TYPE, SYNC_UPDATE_TYPE};
use crate::bucket_targets::arn::ARN;
use crate::bucket_targets::bucket_target::BucketTarget;
use crate::bucket_targets::target_update_type::TargetUpdateType;

/// ParseARN return ARN struct from string in arn format.
pub fn parse_arn(text: &str) -> Result<ARN> {
    // ARN must be in the format of arn:minio:<Type>:<REGION>:<ID>:<remote-bucket>
    if !text.starts_with("arn:minio:") {
        return Err(anyhow!("Invalid ARN {text}"));
    }

    let tokens: Vec<&str> = text.split(':').collect();
    if tokens.len() != 6 {
        return Err(anyhow!("Invalid ARN {text}"));
    }

    if tokens[4] == "" || tokens[5] == "" {
        return Err(anyhow!("Invalid ARN {text}"));
    }

    Ok(ARN {
        type_: ServiceType::from(tokens[2]),
        region: tokens[3].to_string(),
        id: tokens[4].to_string(),
        bucket: tokens[5].to_string(),
    })
}

fn is_zero_i64(value: &i64) -> bool {
    *value == 0
}

pub(super) fn targets_from_json<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Vec<BucketTarget>, D::Error> {
    use serde::Deserialize;
    Ok(Option::<Vec<BucketTarget>>::deserialize(deserializer)?.unwrap_or_default())
}

/// GetTargetUpdateOps returns the update operations requested in the query values.
pub fn get_target_update_ops(values: &s3lite_urlkit::Values) -> Vec<TargetUpdateType> {
    let mut ops: Vec<TargetUpdateType> = Vec::new();
    for op in [
        CREDENTIALS_UPDATE_TYPE,
        SYNC_UPDATE_TYPE,
        PROXY_UPDATE_TYPE,
        BANDWIDTH_LIMIT_UPDATE_TYPE,
        HEALTH_CHECK_DURATION_UPDATE_TYPE,
        PATH_UPDATE_TYPE,
    ] {
        if values.get_value(op.0) == "true" {
            ops.push(op);
        }
    }
    ops
}
