use serde::{Deserialize, Serialize};
use crate::cmd::storage_datatypes::RenameOptions;
use crate::cmd::storage_datatypes::FileInfo;

// RenameDataHandlerParams are parameters for RenameDataHandler.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct RenameDataHandlerParams {
    #[serde(rename = "id")]
    pub disk_id: String,
    #[serde(rename = "sv")]
    pub src_volume: String,
    #[serde(rename = "sp")]
    pub src_path: String,
    #[serde(rename = "dv")]
    pub dst_volume: String,
    #[serde(rename = "dp")]
    pub dst_path: String,
    #[serde(rename = "fi")]
    pub fi: FileInfo,
    #[serde(rename = "ro")]
    pub opts: RenameOptions,
}
