use crate::trace::go_bytes::go_bytes;
use crate::trace::go_headers::go_headers;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::internal::pubsub::Maskable;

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
    #[serde(rename = "headers", default, skip_serializing_if = "http::HeaderMap::is_empty", with = "go_headers")]
    pub headers: http::HeaderMap,
    #[serde(rename = "body", default, skip_serializing_if = "Vec::is_empty", with = "go_bytes")]
    pub body: Vec<u8>,
    #[serde(rename = "client", default)]
    pub client: String,
}
