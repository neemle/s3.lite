use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

/// SRILMExpiryStatsSummary has status of ILM Expiry rules metadata replication
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRILMExpiryStatsSummary {
    #[serde(rename = "DeploymentID")]
    pub deployment_id: String,
    #[serde(rename = "ILMExpiryRuleMismatch")]
    pub ilm_expiry_rule_mismatch: bool,
    #[serde(rename = "HasILMExpiryRules")]
    pub has_ilm_expiry_rules: bool,
    #[serde(rename = "APIVersion")]
    pub api_version: String,
}
