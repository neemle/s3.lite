use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

/// SRIAMPolicy - represents an IAM policy.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRIAMPolicy {
    #[serde(rename = "policy", with = "admin_rawjson")]
    pub policy: Vec<u8>, // json.RawMessage
    #[serde(rename = "updatedAt", serialize_with = "ser_go_time")]
    pub updated_at: Timestamp,
}
