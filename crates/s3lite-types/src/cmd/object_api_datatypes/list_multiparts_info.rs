use serde::{Deserialize, Serialize};
use crate::cmd::object_api_datatypes::MultipartInfo;

impl ListMultipartsInfo {

}

// ListMultipartsInfo - represents bucket resources for incomplete multipart uploads.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ListMultipartsInfo {
    // Together with upload-id-marker, this parameter specifies the multipart upload
    // after which listing should begin.
    #[serde(rename = "KeyMarker")]
    pub key_marker: String,

    // Together with key-marker, specifies the multipart upload after which listing
    // should begin. If key-marker is not specified, the upload-id-marker parameter
    // is ignored.
    #[serde(rename = "UploadIDMarker")]
    pub upload_id_marker: String,

    // When a list is truncated, this element specifies the value that should be
    // used for the key-marker request parameter in a subsequent request.
    #[serde(rename = "NextKeyMarker")]
    pub next_key_marker: String,

    // When a list is truncated, this element specifies the value that should be
    // used for the upload-id-marker request parameter in a subsequent request.
    #[serde(rename = "NextUploadIDMarker")]
    pub next_upload_id_marker: String,

    // Maximum number of multipart uploads that could have been included in the
    // response.
    #[serde(rename = "MaxUploads")]
    pub max_uploads: i32,

    // Indicates whether the returned list of multipart uploads is truncated. A
    // value of true indicates that the list was truncated. The list can be truncated
    // if the number of multipart uploads exceeds the limit allowed or specified
    // by max uploads.
    #[serde(rename = "IsTruncated")]
    pub is_truncated: bool,

    // List of all pending uploads.
    #[serde(rename = "Uploads")]
    pub uploads: Vec<MultipartInfo>,

    // When a prefix is provided in the request, The result contains only keys
    // starting with the specified prefix.
    #[serde(rename = "Prefix")]
    pub prefix: String,

    // A character used to truncate the object prefixes.
    // NOTE: only supported delimiter is '/'.
    #[serde(rename = "Delimiter")]
    pub delimiter: String,

    // CommonPrefixes contains all (if there are any) keys between Prefix and the
    // next occurrence of the string specified by delimiter.
    #[serde(rename = "CommonPrefixes")]
    pub common_prefixes: Vec<String>,

    #[serde(rename = "EncodingType")]
    pub encoding_type: String, // Not supported yet.
}
