use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// MultipartInfo captures metadata information about the uploadId
// this data structure is used primarily for some internal purposes
// for verifying upload type such as was the upload
// - encrypted
// - compressed
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MultipartInfo {
    // Name of the bucket.
    #[serde(rename = "Bucket")]
    pub bucket: String,

    // Name of the object.
    #[serde(rename = "Object")]
    pub object: String,

    // Upload ID identifying the multipart upload whose parts are being listed.
    #[serde(rename = "UploadID")]
    pub upload_id: String,

    // Date and time at which the multipart upload was initiated.
    #[serde(rename = "Initiated")]
    pub initiated: Timestamp,

    // Any metadata set during InitMultipartUpload, including encryption headers.
    #[serde(rename = "UserDefined")]
    pub user_defined: HashMap<String, String>,
}
