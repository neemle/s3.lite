//! Items lowered out of `cmd/handler_utils/part_01_copy_directive` so that the crates form a DAG (services split, phase A).

use std::collections::HashMap;
use std::sync::LazyLock;
use s3lite_ctx::Ctx;
use s3lite_auth::auth;
use crate::internal::handlers;
use crate::internal::http as xhttp;
// accessDirective (moved down into s3lite-types, W3 relocation R3).
pub use s3lite_types::reloc::reserved::ACCESS_DIRECTIVE;

// mapping of internal headers to allowed replication headers
pub static VALID_SSE_REPLICATION_HEADERS: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let mut m = HashMap::new();
    m.insert(format!("{RESERVED_METADATA_PREFIX}Server-Side-Encryption-Sealed-Key"), "X-Minio-Replication-Server-Side-Encryption-Sealed-Key".to_string());
    m.insert(format!("{RESERVED_METADATA_PREFIX}Server-Side-Encryption-Seal-Algorithm"), "X-Minio-Replication-Server-Side-Encryption-Seal-Algorithm".to_string());
    m.insert(format!("{RESERVED_METADATA_PREFIX}Server-Side-Encryption-Iv"), "X-Minio-Replication-Server-Side-Encryption-Iv".to_string());
    m.insert(format!("{RESERVED_METADATA_PREFIX}Encrypted-Multipart"), "X-Minio-Replication-Encrypted-Multipart".to_string());
    m.insert(format!("{RESERVED_METADATA_PREFIX}Actual-Object-Size"), "X-Minio-Replication-Actual-Object-Size".to_string());
    // Add more supported headers here.
    m
});

// The effective value of a request field given its headers and form values (see getRequestHeaderOrQueryValue).
pub fn header_or_query_value(header: &xhttp::hdr::GoMap, form: &s3lite_urlkit::Values, name: &str) -> (String, bool) {
    if let (Some(values), true) = get_request_values(header, name, &xhttp::hdr::canonical_key(name)) {
        return (values.join(","), true);
    }
    if let (Some(values), true) = get_request_values(&form.0, name, &name.to_lowercase()) {
        return (values.join(","), true);
    }
    (String::new(), false)
}

pub fn get_request_values(values: &xhttp::hdr::GoMap, name: &str, preferred: &str) -> (Option<Vec<String>>, bool) {
    if let Some(value) = values.get(preferred) {
        return (Some(value.clone()), true);
    }

    let (canonical, lower) = (xhttp::hdr::canonical_key(name), name.to_lowercase());
    for key in [canonical, lower] {
        if key == preferred {
            continue;
        }
        if let Some(value) = values.get(&key) {
            return (Some(value.clone()), true);
        }
    }

    // Multiple differently-cased spellings are malformed but were previously
    // accepted. Pick one deterministically instead of depending on map order.
    let mut matched = String::new();
    for key in values.keys() {
        if key.eq_ignore_ascii_case(name) && (matched.is_empty() || *key < matched) {
            matched = key.clone();
        }
    }
    if !matched.is_empty() {
        return (values.get(&matched).cloned(), true);
    }
    (None, false)
}
