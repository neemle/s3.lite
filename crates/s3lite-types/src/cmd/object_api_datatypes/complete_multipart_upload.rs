use serde::{Deserialize, Serialize};
use crate::cmd::object_api_datatypes::CompletePart;

// CompleteMultipartUpload - represents list of parts which are completed, this is sent by the
// client during CompleteMultipartUpload request.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CompleteMultipartUpload {
    #[serde(rename = "Part", default)]
    pub parts: Vec<CompletePart>,
}
