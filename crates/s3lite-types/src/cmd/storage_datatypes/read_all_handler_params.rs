use serde::{Deserialize, Serialize};

// ReadAllHandlerParams are parameters for ReadAllHandler.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct ReadAllHandlerParams {
    #[serde(rename = "id")]
    pub disk_id: String,
    #[serde(rename = "v")]
    pub volume: String,
    #[serde(rename = "fp")]
    pub file_path: String,
}
