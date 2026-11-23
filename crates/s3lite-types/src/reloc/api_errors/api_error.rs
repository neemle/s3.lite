use http::StatusCode;
use s3lite_xmlio as xml;
use serde::{Deserialize, Serialize};

// The numeric HTTP status of an API error.
pub const fn http_status(code: StatusCode) -> i32 {
    code.as_u16() as i32
}

// APIError structure
#[derive(Debug, Clone, Default, PartialEq)]
pub struct APIError {
    pub code: String,
    pub description: String,
    pub http_status_code: i32,
    pub object_size: String,
    pub range_requested: String,
}

// APIErrorResponse - error response format
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "Error")]
pub struct APIErrorResponse {
    #[serde(skip)]
    pub xml_name: xml::Name,
    #[serde(rename = "Code")]
    pub code: String,
    #[serde(rename = "Message")]
    pub message: String,
    #[serde(rename = "Key", skip_serializing_if = "String::is_empty")]
    pub key: String,
    #[serde(rename = "BucketName", skip_serializing_if = "String::is_empty")]
    pub bucket_name: String,
    #[serde(rename = "Resource")]
    pub resource: String,
    #[serde(rename = "Region", skip_serializing_if = "String::is_empty")]
    pub region: String,
    #[serde(rename = "RequestId")]
    pub request_id: String,
    #[serde(rename = "HostId")]
    pub host_id: String,
    #[serde(rename = "ActualObjectSize", skip_serializing_if = "String::is_empty")]
    pub actual_object_size: String,
    #[serde(rename = "RangeRequested", skip_serializing_if = "String::is_empty")]
    pub range_requested: String,
}
