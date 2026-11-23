use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;
use crate::site_replication::sr_policy_mapping::SRPolicyMapping;
use crate::site_replication::sriam_user::SRIAMUser;
use crate::site_replication::sr_group_info::SRGroupInfo;
use crate::site_replication::sr_svc_acc_change::SRSvcAccChange;
use crate::site_replication::srsts_credential::SRSTSCredential;
use crate::site_replication::ilm_expiry_rule::ILMExpiryRule;

/// SRIAMItem - represents an IAM object that will be copied to a peer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRIAMItem {
    #[serde(rename = "type")]
    pub type_: String,

    // Name and Policy
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "policy", with = "admin_rawjson", skip_serializing_if = "Vec::is_empty")]
    pub policy: Vec<u8>, // json.RawMessage

    // Policy mapping
    #[serde(rename = "policyMapping")]
    pub policy_mapping: Option<SRPolicyMapping>,

    // CreateUser/UpdateUser/DeleteUser
    #[serde(rename = "iamUser")]
    pub iam_user: Option<SRIAMUser>,

    // GroupInfo - used for group creation and membership changes
    #[serde(rename = "groupInfo")]
    pub group_info: Option<SRGroupInfo>,

    // ServiceAccountChange - service account update
    #[serde(rename = "serviceAccountChange")]
    pub svc_acc_change: Option<SRSvcAccChange>,

    // STSCredential - STS account info
    #[serde(rename = "stsCredential")]
    pub sts_credential: Option<SRSTSCredential>,

    // ILMExpiryRule - ILM expiry rule
    #[serde(rename = "ilmExpiryRule", skip_serializing_if = "Option::is_none")]
    pub ilm_expiry_rule: Option<ILMExpiryRule>,

    // Time at which the entity was updated
    #[serde(rename = "updatedAt", serialize_with = "ser_go_time")]
    pub updated_at: Timestamp,
}
