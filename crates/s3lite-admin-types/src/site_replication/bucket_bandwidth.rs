use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

/// BucketBandwidth has default bandwidth limit per bucket in bytes/sec
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BucketBandwidth {
    #[serde(rename = "bandwidthLimitPerBucket")]
    pub limit: u64,
    #[serde(rename = "set")]
    pub is_set: bool,
    #[serde(rename = "updatedAt")]
    pub updated_at: Timestamp,
}
