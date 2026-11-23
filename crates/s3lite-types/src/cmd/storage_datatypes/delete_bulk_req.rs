use serde::{Deserialize, Serialize};

// DeleteBulkReq - send multiple paths in same delete request.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct DeleteBulkReq {
    #[serde(rename = "p")]
    pub paths: Vec<String>,
}
