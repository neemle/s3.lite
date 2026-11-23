use serde::{Deserialize, Serialize};

// NewMultipartUploadResult contains information about a newly created multipart upload.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NewMultipartUploadResult {
    #[serde(rename = "UploadID")]
    pub upload_id: String,
    #[serde(rename = "ChecksumAlgo")]
    pub checksum_algo: String,
    #[serde(rename = "ChecksumType")]
    pub checksum_type: String,
}
