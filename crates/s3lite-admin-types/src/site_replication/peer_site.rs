use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------------------------
// Peers
// ---------------------------------------------------------------------------------------------

/// PeerSite - represents a cluster/site to be added to the set of replicated sites.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PeerSite {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "endpoints")]
    pub endpoint: String,
    #[serde(rename = "accessKey")]
    pub access_key: String,
    #[serde(rename = "secretKey")]
    pub secret_key: String,
}
