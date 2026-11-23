use serde::{Deserialize, Serialize};

// ListDirResult - ListDir()'s response.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct ListDirResult {
    #[serde(rename = "e")]
    pub entries: Vec<String>,
}
