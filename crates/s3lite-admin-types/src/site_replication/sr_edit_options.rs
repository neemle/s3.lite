use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

/// SREditOptions holds SR Edit options
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SREditOptions {
    #[serde(rename = "DisableILMExpiryReplication")]
    pub disable_ilm_expiry_replication: bool,
    #[serde(rename = "EnableILMExpiryReplication")]
    pub enable_ilm_expiry_replication: bool,
}
