use serde::{Deserialize, Serialize};
use crate::cmd::object_api_datatypes::ObjectInfo;

// ListObjectVersionsInfo - container for list objects versions.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ListObjectVersionsInfo {
    // Indicates whether the returned list objects response is truncated. A
    // value of true indicates that the list was truncated. The list can be truncated
    // if the number of objects exceeds the limit allowed or specified
    // by max keys.
    #[serde(rename = "IsTruncated")]
    pub is_truncated: bool,

    // When response is truncated (the IsTruncated element value in the response is true),
    // you can use the key name in this field as marker in the subsequent
    // request to get next set of objects.
    //
    // NOTE: AWS S3 returns NextMarker only if you have delimiter request parameter specified,
    //       s3.lite always returns NextMarker.
    #[serde(rename = "NextMarker")]
    pub next_marker: String,

    // NextVersionIDMarker may be set of IsTruncated is true
    #[serde(rename = "NextVersionIDMarker")]
    pub next_version_id_marker: String,

    // List of objects info for this request.
    #[serde(rename = "Objects")]
    pub objects: Vec<ObjectInfo>,

    // List of prefixes for this request.
    #[serde(rename = "Prefixes")]
    pub prefixes: Vec<String>,
}
