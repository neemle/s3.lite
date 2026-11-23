use serde::{Deserialize, Serialize};
use crate::cmd::storage_datatypes::DeleteOptions;
use crate::cmd::storage_datatypes::FileInfo;

// DeleteVersionHandlerParams are parameters for DeleteVersionHandler
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct DeleteVersionHandlerParams {
    #[serde(rename = "id")]
    pub disk_id: String,
    #[serde(rename = "v")]
    pub volume: String,
    #[serde(rename = "fp")]
    pub file_path: String,
    #[serde(rename = "fdm")]
    pub force_del_marker: bool,
    #[serde(rename = "do")]
    pub opts: DeleteOptions,
    #[serde(rename = "fi")]
    pub fi: FileInfo,
}
