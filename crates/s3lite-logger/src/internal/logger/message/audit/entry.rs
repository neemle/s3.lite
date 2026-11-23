//! PORT OF go-src/internal/logger/message/audit/entry.go (79 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use std::collections::HashMap;
use base64::Engine as _;
use crate::internal::logger::reqinfo::ReqInfoPtr as _;
use crate::internal::store::Store as _;

use crate::admin_types::logger::audit;
use crate::domain::kernel::headerkey::canonical_mime_key;
use crate::internal::logger::AuditCall;

// Header names of the response headers the audit entry reads (the http crate owns the full tables).
const AMZ_REQUEST_ID: &str = "x-amz-request-id";
const E_TAG: &str = "ETag";

// Version - represents the current version of audit log structure.
pub const VERSION: &str = "1";

// NewEntry - constructs an audit entry object with some fields filled
pub fn new_entry(deployment_id: &str) -> audit::Entry {
    audit::Entry {
        version: VERSION.to_string(),
        deployment_id: deployment_id.to_string(),
        time: Timestamp::now(),
        ..Default::default()
    }
}

// ToEntry - constructs an audit entry from a http request and its response
pub fn to_entry(
    call: &AuditCall<'_>,
    req_claims: HashMap<String, serde_json::Value>,
    deployment_id: &str,
) -> audit::Entry {
    let mut entry = new_entry(deployment_id);

    entry.remote_host = call.remote_host.to_string();
    entry.user_agent = first_value(call.request_headers, "user-agent");
    entry.req_claims = req_claims;
    entry.req_host = call.host.to_string();
    entry.req_path = call.path.to_string();
    entry.req_query = query_map(call.raw_query);
    entry.req_header = header_map(call.request_headers);
    entry.request_id = first_value(call.response_headers, AMZ_REQUEST_ID);
    entry.resp_header = response_header_map(call.response_headers);

    entry
}

// The first value of a header ("" when it is absent): Go's `Header.Get`.
fn first_value(headers: &http::HeaderMap, name: &str) -> String {
    headers.get(name).map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned()).unwrap_or_default()
}

// The headers by their canonical names, repeated ones joined with a comma.
fn header_map(headers: &http::HeaderMap) -> HashMap<String, String> {
    headers.keys()
        .map(|name| {
            let values: Vec<String> =
                headers.get_all(name).iter().map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned()).collect();
            (canonical_mime_key(name.as_str()), values.join(","))
        })
        .collect()
}

// The response headers; the server writes ETag under its exact spelling and the entry shows it without the quotes.
fn response_header_map(headers: &http::HeaderMap) -> HashMap<String, String> {
    let mut resp_header = header_map(headers);
    if let Some(etag) = resp_header.remove(&canonical_mime_key(E_TAG)) {
        resp_header.insert(E_TAG.to_string(), etag.trim_matches('"').to_string());
    }
    resp_header
}

// The query parameters, repeated ones joined with a comma (Go's `URL.Query()` joined by `strings.Join(v, ",")`).
fn query_map(raw_query: &str) -> HashMap<String, String> {
    let mut query: HashMap<String, Vec<String>> = HashMap::new();
    for (k, value) in url::form_urlencoded::parse(raw_query.as_bytes()) {
        query.entry(k.into_owned()).or_default().push(value.into_owned());
    }
    query.into_iter().map(|(k, value)| (k, value.join(","))).collect()
}
