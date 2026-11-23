use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub(super) struct IAMErrEntityJson {
    #[serde(rename = "name")]
    pub(super) name: String,
    #[serde(rename = "error", skip_serializing_if = "String::is_empty")]
    pub(super) error: String,
}
