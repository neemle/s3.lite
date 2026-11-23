use serde::{Deserialize, Serialize};

/// ReplicateEditStatus - returns status of edit request.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReplicateEditStatus {
    #[serde(rename = "success")]
    pub success: bool,
    #[serde(rename = "status")]
    pub status: String,
    #[serde(rename = "errorDetail", skip_serializing_if = "String::is_empty")]
    pub err_detail: String,
}
