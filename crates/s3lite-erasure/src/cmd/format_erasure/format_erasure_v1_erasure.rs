use serde::{Deserialize, Serialize};

// anonymous Erasure struct of formatErasureV1
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "formatErasureV1_Erasure")]
pub(crate) struct FormatErasureV1Erasure {
    #[serde(rename = "version", default)]
    pub version: String, // Version of 'xl' format.
    #[serde(rename = "drive", default)]
    pub disk: String, // Disk field carries assigned disk uuid.
    // JBOD field carries the input disk order generated the first
    // time when fresh disks were supplied.
    #[serde(rename = "jbod", default)]
    pub jbod: Vec<String>,
}
