use serde::{Deserialize, Serialize};

// TransitionedObject transitioned object tier and status.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TransitionedObject {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "VersionID")]
    pub version_id: String,
    #[serde(rename = "Tier")]
    pub tier: String,
    #[serde(rename = "FreeVersion")]
    pub free_version: bool,
    #[serde(rename = "Status")]
    pub status: String,
}
