use crate::cmd::*;
use crate::internal::http as xhttp;
use s3lite_kernel::domain::kernel::net as xnet;
use std::collections::HashMap;
use s3lite_types::reloc::replication::equals;
use crate::cmd::{
    ReqHead, bug_log_if,
    header_or_query_value, is_trusted_replication,
    strings_has_prefix_fold,
};
use s3lite_types::domain::types::RequestError;
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_auth::auth;
use crate::internal::handlers;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use bytes::Bytes;
use s3lite_types::cmd::ProxyEndpoint;
use s3lite_kernel::domain::kernel::objnames::{SLASH_SEPARATOR, SYS_RESERVED_BUCKET};
use crate::cmd::handler_utils::constants::{COPY_DIRECTIVE, REPLACE_DIRECTIVE, REPLICATION_TO_INTERNAL_HEADERS, SUPPORTED_HEADERS, USER_METADATA_KEY_PREFIXES};

// accessDirective (moved down into s3lite-types, W3 relocation R3).

// Validates input location is same as configured region
// of s3.lite server.
pub fn is_valid_location(config: HostPorts<'_>, location: &str) -> bool {
    let region = config.site.snapshot().region();
    region.is_empty() || region == location
}

// isDirectiveValid - check if tagging-directive is valid.
pub fn is_directive_valid(v: &str) -> bool {
    // Check if set metadata-directive is valid.
    is_directive_copy(v) || is_directive_replace(v)
}

// Check if the directive COPY is requested.
pub fn is_directive_copy(value: &str) -> bool {
    // By default if directive is not set we
    // treat it as 'COPY' this function returns true.
    value == COPY_DIRECTIVE || value.is_empty()
}

// Check if the directive REPLACE is requested.
pub fn is_directive_replace(value: &str) -> bool {
    value == REPLACE_DIRECTIVE
}

// extractMetadataFromReq extracts metadata from HTTP header and HTTP queryString.
pub fn extract_metadata_from_req(ctx: &Ctx, request_head: &ReqHead) -> Result<HashMap<String, String>> {
    let mut metadata = extract_metadata(ctx, &[&request_head.form().0, &xhttp::hdr::wire_map(&request_head.headers)]);

    // Keep the metadata consumed by object operations in lock-step with policy
    // conditions: an explicitly present header wins, otherwise use the query
    // value accepted by the existing S3-compatible request path.
    for name in [xhttp::AMZ_STORAGE_CLASS, xhttp::AMZ_OBJECT_TAGGING] {
        if let (value, true) = get_request_header_or_query_value(request_head, name) {
            metadata.insert(name.to_string(), value);
        }
    }
    Ok(metadata)
}

// getRequestHeaderOrQueryValue returns the effective value of a request field.
// Header presence takes precedence even when its value is empty. Query lookup
// remains case-insensitive for compatibility with extractMetadataFromReq.
pub fn get_request_header_or_query_value(request_head: &ReqHead, name: &str) -> (String, bool) {
    header_or_query_value(&xhttp::hdr::wire_map(&request_head.headers), request_head.form(), name)
}

pub fn extract_metadata(_ctx: &Ctx, mimes_header: &[&xhttp::hdr::WireMap]) -> HashMap<String, String> {
    let mut metadata: HashMap<String, String> = HashMap::new();

    for hdr in mimes_header {
        // Extract all query values.
        copy_metadata_headers(hdr, &mut metadata);
    }

    // Set content-type to default value if it is not set.
    if !metadata.contains_key(&xhttp::CONTENT_TYPE.to_lowercase()) {
        metadata.insert(xhttp::CONTENT_TYPE.to_lowercase(), "binary/octet-stream".to_string());
    }

    // https://github.com/google/security-research/security/advisories/GHSA-76wf-9vgp-pj7w
    let keys: Vec<String> = metadata.keys().cloned().collect();
    for k in keys {
        if equals(&k, &[xhttp::AMZ_META_UNENCRYPTED_CONTENT_LENGTH, xhttp::AMZ_META_UNENCRYPTED_CONTENT_MD5]) {
            metadata.remove(&k);
        }
    }

    if let Some(content_encoding) = metadata.get(&xhttp::CONTENT_ENCODING.to_lowercase()).cloned() {
        let content_encoding = trim_aws_chunked_content_encoding(&content_encoding);
        if !content_encoding.is_empty() {
            // Make sure to trim and save the content-encoding
            // parameter for a streaming signature which is set
            // to a custom value for example: "aws-chunked,gzip".
            metadata.insert(xhttp::CONTENT_ENCODING.to_lowercase(), content_encoding);
        } else {
            // Trimmed content encoding is empty when the header
            // value is set to "aws-chunked" only.

            // Make sure to delete the content-encoding parameter
            // for a streaming signature which is set to value
            // for example: "aws-chunked"
            metadata.remove(&xhttp::CONTENT_ENCODING.to_lowercase());
        }
    }

    // Success.
    metadata
}

// extractMetadata extracts metadata from map values.
pub fn extract_metadata_from_mime(ctx: &Ctx, v: Option<&xhttp::hdr::WireMap>, map: &mut HashMap<String, String>) -> Result<()> {
    let Some(v) = v else {
        bug_log_if(ctx, anyhow::Error::new(RequestError::InvalidArgument), &[]);
        return Err(anyhow::Error::new(RequestError::InvalidArgument));
    };
    copy_metadata_headers(v, map);
    Ok(())
}

// Saves the ordinary object metadata of the map: the supported headers and the user metadata.
fn copy_metadata_headers(v: &xhttp::hdr::WireMap, map: &mut HashMap<String, String>) {
    let mut nv = xhttp::hdr::WireMap::with_capacity(v.len());
    for (k, kv) in v.iter() {
        // Canonicalize all headers, to remove any duplicates.
        nv.insert(xhttp::hdr::canonical_key(k), kv.clone());
    }

    // Save ordinary object metadata. Replication-only headers are restored only
    // after the request has been validated as a trusted replication write.
    for supported_header in SUPPORTED_HEADERS.iter() {
        if REPLICATION_TO_INTERNAL_HEADERS.contains_key(supported_header) {
            continue;
        }
        if let Some(value) = nv.get(&xhttp::hdr::canonical_key(supported_header)) {
            map.insert(supported_header.clone(), value.join(","));
        }
    }

    for key in v.keys() {
        for prefix in USER_METADATA_KEY_PREFIXES.iter() {
            if !strings_has_prefix_fold(key, prefix) {
                continue;
            }
            // `nv` holds every key of `v` in its canonical spelling, so the lookup always finds it.
            map.insert(key.clone(), nv[&xhttp::hdr::canonical_key(key)].join(","));
            break;
        }
    }
}

// extractReplicationMetadataFromMime restores replication-only metadata after the
// caller has validated that the request is a trusted replication write.
pub fn extract_replication_metadata_from_mime(ctx: &Ctx, v: Option<&xhttp::hdr::WireMap>, map: &mut HashMap<String, String>) -> Result<()> {
    let Some(v) = v else {
        bug_log_if(ctx, anyhow::Error::new(RequestError::InvalidArgument), &[]);
        return Err(anyhow::Error::new(RequestError::InvalidArgument));
    };

    let mut nv = xhttp::hdr::WireMap::with_capacity(v.len());
    for (k, kv) in v.iter() {
        // Canonicalize all headers, to remove any duplicates.
        nv.insert(xhttp::hdr::canonical_key(k), kv.clone());
    }

    // Ordinary object metadata belongs to the caller. Re-extracting it would
    // undo normalization (such as removing aws-chunked) or copy an outer
    // Snowball archive's metadata onto its individual entries.
    for (header, internal_header) in REPLICATION_TO_INTERNAL_HEADERS.iter() {
        if let Some(value) = nv.get(&xhttp::hdr::canonical_key(header)) {
            map.insert(internal_header.clone(), value.join(","));
        }
    }
    Ok(())
}

// Extract request params to be sent with event notification: the caller (the credentials the request was authenticated with,
// empty for an anonymous one), the region of the site and the source of the request.
pub fn extract_req_params(cred: &auth::Credentials, region: String, request_head: &ReqHead, ctx: &Ctx) -> HashMap<String, String> {
    let mut principal_id = cred.access_key.clone();
    if !cred.parent_user.is_empty() {
        principal_id = cred.parent_user.clone();
    }

    // Success.
    let mut m: HashMap<String, String> = HashMap::from([
        ("region".to_string(), region),
        ("principalId".to_string(), principal_id),
        ("sourceIPAddress".to_string(), handlers::get_source_ip(&request_head.source())),
        // Add more fields here.
    ]);
    let range_field = xhttp::hdr::get(&request_head.headers, xhttp::RANGE);
    if !range_field.is_empty() {
        m.insert("range".to_string(), range_field);
    }

    if is_trusted_replication(ctx) {
        m.insert(xhttp::SRV_SOURCE_REPLICATION_REQUEST.to_string(), String::new());
    }
    m
}

// Extract response elements to be sent with event notification.
pub fn extract_resp_elements(headers: &::http::HeaderMap) -> HashMap<String, String> {
    HashMap::from([
        ("requestId".to_string(), xhttp::hdr::get(headers, xhttp::AMZ_REQUEST_ID)),
        ("nodeId".to_string(), xhttp::hdr::get(headers, xhttp::AMZ_REQUEST_HOST_ID)),
        ("content-length".to_string(), xhttp::hdr::get(headers, xhttp::CONTENT_LENGTH)),
        // Add more fields here.
    ])
}

// Trims away `aws-chunked` from the content-encoding header if present.
// Streaming signature clients can have custom content-encoding such as
// `aws-chunked,gzip` here we need to only save `gzip`.
// For more refer http://docs.aws.amazon.com/AmazonS3/latest/API/sigv4-streaming.html
pub fn trim_aws_chunked_content_encoding(content_enc: &str) -> String {
    if content_enc.is_empty() {
        return content_enc.to_string();
    }
    let mut new_encs: Vec<String> = Vec::new();
    for enc in content_enc.split(',') { // strings.SplitSeq
        if !enc.trim_ascii().eq_ignore_ascii_case("aws-chunked") {
            new_encs.push(enc.to_string());
        }
    }
    new_encs.join(",")
}

// Returns "/bucketName/objectName" for path-style or virtual-host-style requests.
pub fn get_resource(path: &str, host: &str, domains: &[String]) -> Result<String> {
    get_resource_of(path, host, domains, Some(SYS_RESERVED_BUCKET))
}

/// [`get_resource`] on a volume that reserves the bucket name `reserved` for its server (none: no name is reserved): the host
/// `<reserved>.<domain>` is the server itself and any other `<bucket>.<domain>` is a bucket, whichever name the product's own
/// control routes have.
pub fn get_resource_of(path: &str, host: &str, domains: &[String], reserved: Option<&str>) -> Result<String> {
    if domains.is_empty() {
        return Ok(path.to_string());
    }

    // If virtual-host-style is enabled construct the "resource" properly.
    let xhost = xnet::parse_host(host)?;

    for domain in domains {
        if is_reserved_host(&xhost.name, domain, reserved) {
            continue;
        }
        let Some(bucket) = xhost.name.strip_suffix(&format!(".{domain}")) else {
            continue;
        };
        return Ok(SLASH_SEPARATOR.to_string() + &path_join(&[bucket, path]));
    }
    Ok(path.to_string())
}

/// Whether `host_name` (a host without its port) is `<reserved>.<domain>`, the server itself on a volume that reserves `reserved`.
/// The one comparison of the virtual-host parser and of the resource of a request.
pub fn is_reserved_host(host_name: &str, domain: &str, reserved: Option<&str>) -> bool {
    reserved.is_some_and(|reserved| host_name == format!("{reserved}.{domain}"))
}

// proxyHttpRequest is the request the transport sends to the endpoint: the method, target, headers and body of the request
// of the head (the Host header is passed on when the request was addressed to another host).
pub(super) fn proxy_http_request(head: &ReqHead, scheme: &str, endpoint: &ProxyEndpoint, body: &Bytes) -> Result<::http::Request<Bytes>> {
    let mut b = ::http::Request::builder().method(head.method.clone()).uri(format!("{scheme}://{}{}", endpoint.host, head.target));
    for (name, value) in &head.headers {
        b = b.header(name, value);
    }
    if !head.host.is_empty() && head.host != endpoint.host {
        b = b.header(::http::header::HOST, head.host.as_str());
    }
    if !body.is_empty() && !head.headers.contains_key(::http::header::CONTENT_LENGTH) {
        b = b.header(::http::header::CONTENT_LENGTH, body.len());
    }
    Ok(b.body(body.clone())?)
}

#[cfg(test)]
#[path = "extract_metadata_tests.rs"]
mod extract_metadata_tests;
