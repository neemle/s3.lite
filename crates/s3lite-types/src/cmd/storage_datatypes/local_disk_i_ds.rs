use serde::{Deserialize, Serialize};

// LocalDiskIDs - GetLocalIDs response.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct LocalDiskIDs {
    #[serde(rename = "i")]
    pub i_ds: Vec<String>,
}
