use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::cmd::object_api_datatypes::PartInfo;

// ListPartsInfo - represents list of all parts.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ListPartsInfo {
    // Name of the bucket.
    #[serde(rename = "Bucket")]
    pub bucket: String,

    // Name of the object.
    #[serde(rename = "Object")]
    pub object: String,

    // Upload ID identifying the multipart upload whose parts are being listed.
    #[serde(rename = "UploadID")]
    pub upload_id: String,

    // The class of storage used to store the object.
    #[serde(rename = "StorageClass")]
    pub storage_class: String,

    // Part number after which listing begins.
    #[serde(rename = "PartNumberMarker")]
    pub part_number_marker: i32,

    // When a list is truncated, this element specifies the last part in the list,
    // as well as the value to use for the part-number-marker request parameter
    // in a subsequent request.
    #[serde(rename = "NextPartNumberMarker")]
    pub next_part_number_marker: i32,

    // Maximum number of parts that were allowed in the response.
    #[serde(rename = "MaxParts")]
    pub max_parts: i32,

    // Indicates whether the returned list of parts is truncated.
    #[serde(rename = "IsTruncated")]
    pub is_truncated: bool,

    // List of all parts.
    #[serde(rename = "Parts")]
    pub parts: Vec<PartInfo>,

    // Any metadata set during InitMultipartUpload, including encryption headers.
    #[serde(rename = "UserDefined")]
    pub user_defined: HashMap<String, String>,

    // ChecksumAlgorithm if set
    #[serde(rename = "ChecksumAlgorithm")]
    pub checksum_algorithm: String,

    // ChecksumType if set
    #[serde(rename = "ChecksumType")]
    pub checksum_type: String,
}
