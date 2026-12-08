use crate::trace::base64_bytes;
use crate::trace::header_lists;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};

// TraceRequestInfo represents trace of http request
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TraceRequestInfo {
    #[serde(rename = "time", default)]
    pub time: Timestamp,
    #[serde(rename = "proto", default)]
    pub proto: String,
    #[serde(rename = "method", default)]
    pub method: String,
    #[serde(rename = "path", default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(rename = "rawquery", default, skip_serializing_if = "String::is_empty")]
    pub raw_query: String,
    #[serde(rename = "headers", default, skip_serializing_if = "http::HeaderMap::is_empty", with = "header_lists")]
    pub headers: http::HeaderMap,
    #[serde(rename = "body", default, skip_serializing_if = "Vec::is_empty", with = "base64_bytes")]
    pub body: Vec<u8>,
    #[serde(rename = "client", default)]
    pub client: String,
}
