use serde::{Deserialize, Serialize};

// RenamePartHandlerParams are parameters for RenamePartHandler.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct RenamePartHandlerParams {
    #[serde(rename = "id")]
    pub disk_id: String,
    #[serde(rename = "sv")]
    pub src_volume: String,
    #[serde(rename = "sp")]
    pub src_file_path: String,
    #[serde(rename = "dv")]
    pub dst_volume: String,
    #[serde(rename = "dp")]
    pub dst_file_path: String,
    #[serde(rename = "m")]
    pub meta: Vec<u8>,
    #[serde(rename = "kp")]
    pub skip_parent: String,
}
