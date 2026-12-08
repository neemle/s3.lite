//! Items lowered out of `cmd/handler_utils/part_01_copy_directive` so that the crates form a DAG (services split, phase A).

use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use std::collections::HashMap;
use std::sync::LazyLock;
use crate::internal::http as xhttp;
// accessDirective (moved down into s3lite-types, W3 relocation R3).
pub use s3lite_types::reloc::reserved::ACCESS_DIRECTIVE;

// mapping of internal headers to allowed replication headers
pub static VALID_SSE_REPLICATION_HEADERS: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let mut m = HashMap::new();
    m.insert(format!("{RESERVED_METADATA_PREFIX}Server-Side-Encryption-Sealed-Key"), xhttp::SRV_REPLICATION_SSE_SEALED_KEY.get().to_string());
    m.insert(format!("{RESERVED_METADATA_PREFIX}Server-Side-Encryption-Seal-Algorithm"), xhttp::SRV_REPLICATION_SSE_SEAL_ALGORITHM.get().to_string());
    m.insert(format!("{RESERVED_METADATA_PREFIX}Server-Side-Encryption-Iv"), xhttp::SRV_REPLICATION_SSE_IV.get().to_string());
    m.insert(format!("{RESERVED_METADATA_PREFIX}Encrypted-Multipart"), xhttp::SRV_REPLICATION_ENCRYPTED_MULTIPART.get().to_string());
    m.insert(format!("{RESERVED_METADATA_PREFIX}Actual-Object-Size"), xhttp::SRV_REPLICATION_ACTUAL_OBJECT_SIZE.get().to_string());
    // Add more supported headers here.
    m
});

// The effective value of a request field given its headers and form values (see getRequestHeaderOrQueryValue).
pub fn header_or_query_value(header: &xhttp::hdr::WireMap, form: &s3lite_urlkit::Values, name: &str) -> (String, bool) {
    if let (Some(values), true) = get_request_values(header, name, &xhttp::hdr::canonical_key(name)) {
        return (values.join(","), true);
    }
    if let (Some(values), true) = get_request_values(&form.0, name, &name.to_lowercase()) {
        return (values.join(","), true);
    }
    (String::new(), false)
}

pub fn get_request_values(values: &xhttp::hdr::WireMap, name: &str, preferred: &str) -> (Option<Vec<String>>, bool) {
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
    if let Some((_, value)) = values.iter()
        .filter(|(key, _)| key.eq_ignore_ascii_case(name))
        .min_by(|(left, _), (right, _)| left.cmp(right))
    {
        return (Some(value.clone()), true);
    }
    (None, false)
}
