use serde::{Deserialize, Serialize};

// ReadPartsReq - send multiple part paths to read from
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct ReadPartsReq {
    #[serde(rename = "p")]
    pub paths: Vec<String>,
}
