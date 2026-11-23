use serde::{Deserialize, Serialize};
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::storage_datatypes::UpdateMetadataOpts;

// MetadataHandlerParams is request info for UpdateMetadataHandle and WriteMetadataHandler.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct MetadataHandlerParams {
    #[serde(rename = "id")]
    pub disk_id: String,
    #[serde(rename = "v")]
    pub volume: String,
    #[serde(rename = "ov")]
    pub orig_volume: String,
    #[serde(rename = "fp")]
    pub file_path: String,
    #[serde(rename = "uo")]
    pub update_opts: UpdateMetadataOpts,
    #[serde(rename = "fi")]
    pub fi: FileInfo,
}
