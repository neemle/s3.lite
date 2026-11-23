use serde::{Deserialize, Serialize};

// WriteAllHandlerParams are parameters for WriteAllHandler.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct WriteAllHandlerParams {
    #[serde(rename = "id")]
    pub disk_id: String,
    #[serde(rename = "v")]
    pub volume: String,
    #[serde(rename = "fp")]
    pub file_path: String,
    #[serde(rename = "b")]
    pub buf: Vec<u8>,
}
