use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;
use crate::site_replication::peer_info::PeerInfo;

/// SiteReplicationInfo - contains cluster replication information.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SiteReplicationInfo {
    #[serde(rename = "enabled")]
    pub enabled: bool,
    #[serde(rename = "name", skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(rename = "sites", skip_serializing_if = "Vec::is_empty")]
    pub sites: Vec<PeerInfo>,
    #[serde(rename = "serviceAccountAccessKey", skip_serializing_if = "String::is_empty")]
    pub service_account_access_key: String,
}
