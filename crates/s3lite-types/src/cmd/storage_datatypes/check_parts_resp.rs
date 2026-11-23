use serde::{Deserialize, Serialize};

// CheckPartsResp is a response of the storage CheckParts and VerifyFile APIs
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct CheckPartsResp {
    #[serde(rename = "r")]
    pub results: Vec<i32>,
}
