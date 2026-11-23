use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;
use crate::site_replication::peer_info::PeerInfo;

/// SRPeerJoinReq - arg body for SRPeerJoin
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRPeerJoinReq {
    #[serde(rename = "svcAcctAccessKey")]
    pub svc_acct_access_key: String,
    #[serde(rename = "svcAcctSecretKey")]
    pub svc_acct_secret_key: String,
    #[serde(rename = "svcAcctParent")]
    pub svc_acct_parent: String,

    #[serde(rename = "peers")]
    pub peers: HashMap<String, PeerInfo>,
    #[serde(rename = "updatedAt")]
    pub updated_at: Timestamp,
}
