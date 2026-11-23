use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};
use crate::types::error_response::ErrorResponse;

/// ToErrorResponse - Returns parsed ErrorResponse struct from body and
/// http headers.
///
/// For example:
///
///   import s3 "s3client"
///   ...
///   ...
///   reader, stat, err := s3.GetObject(...)
///   if err != nil {
///      resp := s3.ToErrorResponse(err)
///   }
///   ...
pub fn to_error_response(err: &anyhow::Error) -> ErrorResponse {
    for cause in err.chain() {
        if let Some(error) = s3lite_errkit::find::<_, ErrorResponse>(&cause) {
            return error.clone();
        }
    }
    ErrorResponse::default()
}

/// IsNetworkOrHostDown - if there was a network error or if the host is down.
/// expectTimeouts indicates that *context* timeouts are expected and does not
/// indicate a downed host. Other timeouts still returns down.
pub fn is_network_or_host_down(err: &anyhow::Error, expect_timeouts: bool) -> bool {
    for cause in err.chain() {
        if let Some(ioe) = s3lite_errkit::find::<_, std::io::Error>(&cause) {
            use std::io::ErrorKind::*;
            match ioe.kind() {
                ConnectionRefused | ConnectionReset | ConnectionAborted | NotConnected | BrokenPipe | AddrNotAvailable => return true,
                TimedOut => return !expect_timeouts,
                _ => {}
            }
        }
    }
    let message = err.to_string().to_lowercase();
    if message.contains("context canceled") || message.contains("context deadline exceeded") {
        return false;
    }
    message.contains("connection refused")
        || message.contains("no such host")
        || message.contains("connection reset")
        || message.contains("broken pipe")
        || message.contains("network is unreachable")
        || message.contains("no route to host")
        || message.contains("dial tcp")
        || message.contains("lookup ")
        || (!expect_timeouts && (message.contains("i/o timeout") || message.contains("timed out")))
}

/// Tags as a sorted url-encoded query string ("" without tags).
pub(crate) fn encode_user_tags(tags: &HashMap<String, String>) -> String {
    let mut pairs: Vec<(&String, &String)> = tags.iter().collect();
    pairs.sort();
    let mut ser = url::form_urlencoded::Serializer::new(String::new());
    for (k, value) in pairs {
        ser.append_pair(k, value);
    }
    ser.finish()
}

/// Header of a user metadata entry: standard, amz and s3.lite headers keep their name, the rest gets `X-Amz-Meta-`.
pub(super) fn user_metadata_header(key: &str) -> String {
    let lk = key.to_lowercase();
    if is_amz_header(&lk) || is_standard_header(&lk) || is_storage_class_header(&lk) || is_srv_header(&lk) {
        key.to_string()
    } else {
        format!("X-Amz-Meta-{key}")
    }
}

pub(super) fn is_amz_header(lk: &str) -> bool {
    lk.starts_with("x-amz-meta-") || lk.starts_with("x-amz-grant-") || lk == "x-amz-acl" || lk.starts_with("x-amz-server-side-encryption-") || lk == "x-amz-server-side-encryption"
}

pub(super) fn is_storage_class_header(lk: &str) -> bool {
    lk == "x-amz-storage-class"
}

pub(super) fn is_srv_header(lk: &str) -> bool {
    lk.starts_with("x-minio-")
}

pub(super) fn is_standard_header(lk: &str) -> bool {
    matches!(
        lk,
        "content-type" | "cache-control" | "content-encoding" | "content-disposition" | "content-language" | "x-amz-website-redirect-location" | "x-amz-object-lock-mode" | "x-amz-metadata-directive" | "x-amz-object-lock-retain-until-date" | "expires" | "x-amz-tagging"
    )
}
