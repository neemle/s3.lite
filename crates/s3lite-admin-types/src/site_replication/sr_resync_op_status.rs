use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;
use crate::site_replication::resync_bucket_status::ResyncBucketStatus;

/// SRResyncOpStatus - status of resync operation
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRResyncOpStatus {
    #[serde(rename = "op")]
    pub op_type: String, // one of "start" or "cancel"
    #[serde(rename = "id")]
    pub resync_id: String,
    #[serde(rename = "status")]
    pub status: String,
    #[serde(rename = "buckets")]
    pub buckets: Vec<ResyncBucketStatus>,
    #[serde(rename = "errorDetail", skip_serializing_if = "String::is_empty")]
    pub err_detail: String,
}
