use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;
use crate::site_replication::sr_session_policy::SRSessionPolicy;

/// SRSvcAccCreate - create operation
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRSvcAccCreate {
    #[serde(rename = "parent")]
    pub parent: String,
    #[serde(rename = "accessKey")]
    pub access_key: String,
    #[serde(rename = "secretKey")]
    pub secret_key: String,
    #[serde(rename = "groups")]
    pub groups: Vec<String>,
    #[serde(rename = "claims")]
    pub claims: HashMap<String, serde_json::Value>,
    #[serde(rename = "sessionPolicy", with = "admin_rawjson")]
    pub session_policy: SRSessionPolicy,
    #[serde(rename = "status")]
    pub status: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "description")]
    pub description: String,
    #[serde(rename = "expiration", skip_serializing_if = "Option::is_none")]
    pub expiration: Option<Timestamp>,
    #[serde(rename = "apiVersion", skip_serializing_if = "String::is_empty")]
    pub api_version: String,
}
