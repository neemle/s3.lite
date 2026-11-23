use serde::{Deserialize, Serialize};
use crate::cmd::object_api_datatypes::ObjectInfo;

// ListObjectsV2Info - container for list objects version 2.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ListObjectsV2Info {
    // Indicates whether the returned list objects response is truncated. A
    // value of true indicates that the list was truncated. The list can be truncated
    // if the number of objects exceeds the limit allowed or specified
    // by max keys.
    #[serde(rename = "IsTruncated")]
    pub is_truncated: bool,

    // When response is truncated (the IsTruncated element value in the response
    // is true), you can use the key name in this field as marker in the subsequent
    // request to get next set of objects.
    //
    // NOTE: This element is returned only if you have delimiter request parameter
    // specified.
    #[serde(rename = "ContinuationToken")]
    pub continuation_token: String,
    #[serde(rename = "NextContinuationToken")]
    pub next_continuation_token: String,

    // List of objects info for this request.
    #[serde(rename = "Objects")]
    pub objects: Vec<ObjectInfo>,

    // List of prefixes for this request.
    #[serde(rename = "Prefixes")]
    pub prefixes: Vec<String>,
}
