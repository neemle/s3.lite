use crate::SyncStatus;
use serde::{Deserialize, Serialize};
use crate::site_replication::BucketBandwidth;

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
