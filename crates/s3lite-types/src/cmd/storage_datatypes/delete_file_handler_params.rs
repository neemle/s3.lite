use serde::{Deserialize, Serialize};
use crate::cmd::storage_datatypes::DeleteOptions;

// DeleteFileHandlerParams are parameters for DeleteFileHandler
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct DeleteFileHandlerParams {
    #[serde(rename = "id")]
    pub disk_id: String,
    #[serde(rename = "v")]
    pub volume: String,
    #[serde(rename = "fp")]
    pub file_path: String,
    #[serde(rename = "do")]
    pub opts: DeleteOptions,
}
