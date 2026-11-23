use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};

// ---------------------------------------------------------------------------------------------
// Errors

/// ErrorResponse - Is the typed error returned by all API operations.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ErrorResponse {
    #[serde(rename = "Code", default)]
    pub code: String,
    #[serde(rename = "Message", default)]
    pub message: String,
    #[serde(rename = "BucketName", default)]
    pub bucket_name: String,
    #[serde(rename = "Key", default)]
    pub key: String,
    #[serde(rename = "RequestId", default)]
    pub request_id: String,
    #[serde(rename = "HostId", default)]
    pub host_id: String,
    #[serde(rename = "Region", default)]
    pub region: String,
    #[serde(rename = "Server", default)]
    pub server: String,
    #[serde(skip)]
    pub status_code: i32,
}

impl std::fmt::Display for ErrorResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for ErrorResponse {}
