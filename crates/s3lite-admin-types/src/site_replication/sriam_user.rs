use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

/// SRIAMUser - represents a regular (IAM) user to be replicated. A nil UserReq
/// implies that a user delete operation should be replicated on the peer cluster.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRIAMUser {
    #[serde(rename = "accessKey")]
    pub access_key: String,
    #[serde(rename = "isDeleteReq")]
    pub is_delete_req: bool,
    #[serde(rename = "userReq")]
    pub user_req: Option<AddOrUpdateUserReq>,
}
