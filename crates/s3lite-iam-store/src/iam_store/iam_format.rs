use crate::prelude::*;

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(rename = "iamFormat")]
pub struct IamFormat {
    #[serde(rename = "version")]
    pub version: i64,
}
