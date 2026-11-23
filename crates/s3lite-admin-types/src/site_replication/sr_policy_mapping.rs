use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

// ---------------------------------------------------------------------------------------------
// IAM items
// ---------------------------------------------------------------------------------------------

/// SRPolicyMapping - represents mapping of a policy to a user or group.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRPolicyMapping {
    #[serde(rename = "userOrGroup")]
    pub user_or_group: String,
    #[serde(rename = "userType")]
    pub user_type: i32,
    #[serde(rename = "isGroup")]
    pub is_group: bool,
    #[serde(rename = "policy")]
    pub policy: String,
    #[serde(rename = "updatedAt", serialize_with = "ser_go_time")]
    pub updated_at: Timestamp,
}
