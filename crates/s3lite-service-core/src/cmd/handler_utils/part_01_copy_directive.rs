use s3lite_host_ports::host::HostPorts;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::collections::HashMap;
use s3lite_types::reloc::replication::REPLICATION_SSEC_CHECKSUM_HEADER;
use crate::cmd::ReqHead;
use s3lite_types::domain::types::RequestError;
use anyhow::Result;
use crate::cmd::bug_log_if;
use s3lite_types::reloc::replication::equals;
use crate::cmd::header_or_query_value;
use crate::cmd::is_trusted_replication;
use crate::cmd::strings_has_prefix_fold;
use std::sync::LazyLock;
use s3lite_ctx::Ctx;
use s3lite_auth::auth;
use crate::internal::handlers;
use crate::internal::http as xhttp;

pub const COPY_DIRECTIVE: &str = "COPY";
pub const REPLACE_DIRECTIVE: &str = "REPLACE";
// accessDirective (moved down into s3lite-types, W3 relocation R3).

// Validates input location is same as configured region
// of s3.lite server.
pub fn is_valid_location(config: HostPorts<'_>, location: &str) -> bool {
    let region = config.site.snapshot().region();
    region.is_empty() || region == location
}

// Supported headers that needs to be extracted.
pub static SUPPORTED_HEADERS: LazyLock<Vec<String>> = LazyLock::new(|| vec![
    "content-type".to_string(),
    "cache-control".to_string(),
    "content-language".to_string(),
    "content-encoding".to_string(),
    "content-disposition".to_string(),
    "x-amz-storage-class".to_string(),
    xhttp::AMZ_STORAGE_CLASS.to_string(),
    xhttp::AMZ_OBJECT_TAGGING.to_string(),
    "expires".to_string(),
    "X-Minio-Replication-Server-Side-Encryption-Sealed-Key".to_string(),
    "X-Minio-Replication-Server-Side-Encryption-Seal-Algorithm".to_string(),
    "X-Minio-Replication-Server-Side-Encryption-Iv".to_string(),
    "X-Minio-Replication-Encrypted-Multipart".to_string(),
    "X-Minio-Replication-Actual-Object-Size".to_string(),
    REPLICATION_SSEC_CHECKSUM_HEADER.to_string(),
    // Add more supported headers here.
]);


// mapping of replication headers to internal headers
pub static REPLICATION_TO_INTERNAL_HEADERS: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let mut m = HashMap::new();
    m.insert("X-Minio-Replication-Server-Side-Encryption-Sealed-Key".to_string(), format!("{RESERVED_METADATA_PREFIX}Server-Side-Encryption-Sealed-Key"));
    m.insert("X-Minio-Replication-Server-Side-Encryption-Seal-Algorithm".to_string(), format!("{RESERVED_METADATA_PREFIX}Server-Side-Encryption-Seal-Algorithm"));
    m.insert("X-Minio-Replication-Server-Side-Encryption-Iv".to_string(), format!("{RESERVED_METADATA_PREFIX}Server-Side-Encryption-Iv"));
    m.insert("X-Minio-Replication-Encrypted-Multipart".to_string(), format!("{RESERVED_METADATA_PREFIX}Encrypted-Multipart"));
    m.insert("X-Minio-Replication-Actual-Object-Size".to_string(), format!("{RESERVED_METADATA_PREFIX}Actual-Object-Size"));
    m.insert(REPLICATION_SSEC_CHECKSUM_HEADER.to_string(), REPLICATION_SSEC_CHECKSUM_HEADER.to_string());
    // Add more supported headers here.
    m
});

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

// userMetadataKeyPrefixes contains the prefixes of used-defined metadata keys.
// All values stored with a key starting with one of the following prefixes
// must be extracted from the header.
pub static USER_METADATA_KEY_PREFIXES: LazyLock<Vec<String>> = LazyLock::new(|| vec![
    "x-amz-meta-".to_string(),
    "x-minio-meta-".to_string(),
]);

// extractMetadataFromReq extracts metadata from HTTP header and HTTP queryString.
pub fn extract_metadata_from_req(ctx: &Ctx, request_head: &ReqHead) -> Result<HashMap<String, String>> {
    let mut metadata = extract_metadata(ctx, &[&request_head.form().0, &xhttp::hdr::go_map(&request_head.headers)])?;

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
    header_or_query_value(&xhttp::hdr::go_map(&request_head.headers), request_head.form(), name)
}



pub fn extract_metadata(ctx: &Ctx, mimes_header: &[&xhttp::hdr::GoMap]) -> Result<HashMap<String, String>> {
    let mut metadata: HashMap<String, String> = HashMap::new();

    for hdr in mimes_header {
        // Extract all query values.
        extract_metadata_from_mime(ctx, Some(hdr), &mut metadata)?;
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
    Ok(metadata)
}

// extractMetadata extracts metadata from map values.
pub fn extract_metadata_from_mime(ctx: &Ctx, v: Option<&xhttp::hdr::GoMap>, map: &mut HashMap<String, String>) -> Result<()> {
    let Some(v) = v else {
        bug_log_if(ctx, anyhow::Error::new(RequestError::InvalidArgument), &[]);
        return Err(anyhow::Error::new(RequestError::InvalidArgument));
    };

    let mut nv = xhttp::hdr::GoMap::with_capacity(v.len());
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
    Ok(())
}

// extractReplicationMetadataFromMime restores replication-only metadata after the
// caller has validated that the request is a trusted replication write.
pub fn extract_replication_metadata_from_mime(ctx: &Ctx, v: Option<&xhttp::hdr::GoMap>, map: &mut HashMap<String, String>) -> Result<()> {
    let Some(v) = v else {
        bug_log_if(ctx, anyhow::Error::new(RequestError::InvalidArgument), &[]);
        return Err(anyhow::Error::new(RequestError::InvalidArgument));
    };

    let mut nv = xhttp::hdr::GoMap::with_capacity(v.len());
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
        if enc != "aws-chunked" {
            new_encs.push(enc.to_string());
        }
    }
    new_encs.join(",")
}

