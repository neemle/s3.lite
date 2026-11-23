use serde::{Deserialize, Serialize};

// DeleteVersionsErrsResp - collection of delete errors
// for bulk version deletes
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct DeleteVersionsErrsResp {
    #[serde(rename = "e")]
    pub errs: Vec<String>,
}
