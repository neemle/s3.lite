use crate::site_replication::part_01_site_repl_api_version::SREntityType;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

/// SRStatusOptions holds SR status options
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRStatusOptions {
    #[serde(rename = "Buckets")]
    pub buckets: bool,
    #[serde(rename = "Policies")]
    pub policies: bool,
    #[serde(rename = "Users")]
    pub users: bool,
    #[serde(rename = "Groups")]
    pub groups: bool,
    #[serde(rename = "Metrics")]
    pub metrics: bool,
    #[serde(rename = "PeerState")]
    pub peer_state: bool,
    #[serde(rename = "ILMExpiryRules")]
    pub ilm_expiry_rules: bool,
    #[serde(rename = "ShowDeleted")]
    pub show_deleted: bool,
    #[serde(rename = "Entity")]
    pub entity: SREntityType,
    #[serde(rename = "EntityValue")]
    pub entity_value: String,
}
