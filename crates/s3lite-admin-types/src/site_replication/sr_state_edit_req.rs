use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::site_replication::PeerInfo;

/// SRStateEditReq - arg body for SRStateEditReq
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRStateEditReq {
    #[serde(rename = "peers")]
    pub peers: HashMap<String, PeerInfo>,
    #[serde(rename = "updatedAt")]
    pub updated_at: Timestamp,
}
