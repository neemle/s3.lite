use serde::{Deserialize, Serialize};

// DiskInfoOptions options for requesting custom results.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct DiskInfoOptions {
    #[serde(rename = "id")]
    pub disk_id: String,
    #[serde(rename = "m")]
    pub metrics: bool,
    #[serde(rename = "np")]
    pub no_op: bool,
}
