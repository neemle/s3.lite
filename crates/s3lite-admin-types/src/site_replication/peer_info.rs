use crate::SyncStatus;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;
use crate::site_replication::bucket_bandwidth::BucketBandwidth;

/// PeerInfo - contains some properties of a cluster peer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PeerInfo {
    #[serde(rename = "endpoint")]
    pub endpoint: String,
    // Name is local only and not sent to other peers.
    #[serde(rename = "name")]
    pub name: String,
    // Only enabled in "admin info"
    #[serde(rename = "deploymentID")]
    pub deployment_id: String,
    #[serde(rename = "sync")]
    pub sync_state: SyncStatus, // whether to enable| disable synchronous replication
    #[serde(rename = "defaultbandwidth")]
    pub default_bandwidth: BucketBandwidth, // bandwidth limit per bucket in bytes/sec
    #[serde(rename = "replicate-ilm-expiry")]
    pub replicate_ilm_expiry: bool,
}
