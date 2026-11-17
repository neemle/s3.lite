//! PORT OF go-src/internal/logger/message/audit/entry.go (79 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;

use crate::admin_types::logger::audit;
use crate::domain::kernel::headerkey::canonical_mime_key;
use crate::internal::logger::AuditCall;

// Header names of the response headers the audit entry reads (the http crate owns the full tables).
const AmzRequestID: &str = "x-amz-request-id";
const ETag: &str = "ETag";

// Version - represents the current version of audit log structure.
pub const Version: &str = "1";

// NewEntry - constructs an audit entry object with some fields filled
pub fn NewEntry(deploymentID: &str) -> audit::Entry {
    audit::Entry {
        Version: Version.to_string(),
        DeploymentID: deploymentID.to_string(),
        Time: Timestamp::now(),
        ..Default::default()
    }
}

// ToEntry - constructs an audit entry from a http request and its response
pub fn ToEntry(
    call: &AuditCall<'_>,
    reqClaims: HashMap<String, serde_json::Value>,
    deploymentID: &str,
) -> audit::Entry {
    let mut entry = NewEntry(deploymentID);

    entry.RemoteHost = call.remote_host.to_string();
    entry.UserAgent = first_value(call.request_headers, "user-agent");
    entry.ReqClaims = reqClaims;
    entry.ReqHost = call.host.to_string();
    entry.ReqPath = call.path.to_string();
    entry.ReqQuery = query_map(call.raw_query);
    entry.ReqHeader = header_map(call.request_headers);
    entry.RequestID = first_value(call.response_headers, AmzRequestID);
    entry.RespHeader = response_header_map(call.response_headers);

    entry
}

// The first value of a header ("" when it is absent): Go's `Header.Get`.
fn first_value(h: &http::HeaderMap, name: &str) -> String {
    h.get(name).map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned()).unwrap_or_default()
}

// The headers by their canonical names, repeated ones joined with a comma.
fn header_map(h: &http::HeaderMap) -> HashMap<String, String> {
    h.keys()
        .map(|name| {
            let values: Vec<String> =
                h.get_all(name).iter().map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned()).collect();
            (canonical_mime_key(name.as_str()), values.join(","))
        })
        .collect()
}

// The response headers; the server writes ETag under its exact spelling and the entry shows it without the quotes.
fn response_header_map(h: &http::HeaderMap) -> HashMap<String, String> {
    let mut respHeader = header_map(h);
    if let Some(etag) = respHeader.remove(&canonical_mime_key(ETag)) {
        respHeader.insert(ETag.to_string(), etag.trim_matches('"').to_string());
    }
    respHeader
}

// The query parameters, repeated ones joined with a comma (Go's `URL.Query()` joined by `strings.Join(v, ",")`).
fn query_map(raw_query: &str) -> HashMap<String, String> {
    let mut q: HashMap<String, Vec<String>> = HashMap::new();
    for (k, v) in url::form_urlencoded::parse(raw_query.as_bytes()) {
        q.entry(k.into_owned()).or_default().push(v.into_owned());
    }
    q.into_iter().map(|(k, v)| (k, v.join(","))).collect()
}
