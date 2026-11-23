use serde::{Deserialize, Serialize};

// anonymous struct { Version string `json:"version"` }
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "formatErasureVersionDetect_Erasure")]
pub(crate) struct FormatErasureVersionDetectErasure {
    #[serde(rename = "version", default)]
    pub version: String,
}
