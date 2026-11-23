use crate::trace::go_bytes;
use crate::trace::go_headers;
use super::zero_i64::is_zero_i32;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};

// TraceResponseInfo represents trace of http request
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TraceResponseInfo {
    #[serde(rename = "time", default)]
    pub time: Timestamp,
    #[serde(rename = "headers", default, skip_serializing_if = "http::HeaderMap::is_empty", with = "go_headers")]
    pub headers: http::HeaderMap,
    #[serde(rename = "body", default, skip_serializing_if = "Vec::is_empty", with = "go_bytes")]
    pub body: Vec<u8>,
    #[serde(rename = "statuscode", default, skip_serializing_if = "is_zero_i32")]
    pub status_code: i32,
}
