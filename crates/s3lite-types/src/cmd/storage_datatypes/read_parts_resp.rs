use crate::cmd::xl_storage_format_v1::ObjectPartInfo;
use serde::{Deserialize, Serialize};

// ReadPartsResp - is the response for ReadPartsReq
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct ReadPartsResp {
    #[serde(rename = "is")]
    pub infos: Vec<Option<Box<ObjectPartInfo>>>,
}
