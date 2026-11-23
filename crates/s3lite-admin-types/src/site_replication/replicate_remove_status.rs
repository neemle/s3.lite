use serde::{Deserialize, Serialize};

/// ReplicateRemoveStatus - returns status of unlink request.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReplicateRemoveStatus {
    #[serde(rename = "status")]
    pub status: String,
    #[serde(rename = "errorDetail", skip_serializing_if = "String::is_empty")]
    pub err_detail: String,
}
