use serde::{Deserialize, Serialize};
use crate::cmd::storage_datatypes::FileInfo;

// CheckPartsHandlerParams are parameters for CheckPartsHandler
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct CheckPartsHandlerParams {
    #[serde(rename = "id")]
    pub disk_id: String,
    #[serde(rename = "v")]
    pub volume: String,
    #[serde(rename = "fp")]
    pub file_path: String,
    #[serde(rename = "fi")]
    pub fi: FileInfo,
}
