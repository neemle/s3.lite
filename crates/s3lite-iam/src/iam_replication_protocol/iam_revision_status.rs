use crate::prelude::*;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "iamRevisionStatus")]
pub struct IamRevisionStatus {
    #[serde(rename = "version")]
    pub version: i64,
    #[serde(rename = "node")]
    pub node: String,
    #[serde(rename = "instance")]
    pub instance: String,
    #[serde(rename = "digest")]
    pub digest: String,
}
