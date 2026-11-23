use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

/// ILMExpiryRule - represents an ILM expiry rule
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ILMExpiryRule {
    #[serde(rename = "ilm-rule")]
    pub ilm_rule: String,
    #[serde(rename = "bucket")]
    pub bucket: String,
    #[serde(rename = "updatedAt", serialize_with = "ser_go_time")]
    pub updated_at: Timestamp,
}
