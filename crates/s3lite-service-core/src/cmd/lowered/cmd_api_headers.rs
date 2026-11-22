//! Items lowered out of `cmd/api_headers` so that the crates form a DAG (services split, phase A).

use serde::Serialize;
use crate::cmd::bug_log_if;
use s3lite_time::Timestamp;
use s3lite_crypto::internal::crypto;
use crate::internal::http as xhttp;
use s3lite_s3client::pkg::tags;
use super::mime_words::{B_ENCODING, Q_ENCODING};
use s3lite_ctx::Ctx;
use s3lite_xmlio as xml;

// Encodes the response headers into XML format.
pub fn encode_response<T: Serialize>(response: &T) -> Vec<u8> {
    let mut buffer: Vec<u8> = Vec::new();
    buffer.extend_from_slice(xml::HEADER.as_bytes());
    // xml.NewEncoder(&buf).Encode(response); xml::Marshal writes Go's byte form (vendor/xml/part_03_go_style.rs)
    match xml::marshal(response) {
        Ok(marshaled) => buffer.extend_from_slice(add_stsxmlns(&String::from_utf8_lossy(&marshaled)).as_bytes()),
        Err(error) => {
            bug_log_if(&GLOBAL_CONTEXT, error, &[]);
            return Vec::new();
        }
    }
    buffer
}

// The STS responses carry the namespace of the STS API on their root element (`xml:"https://sts.amazonaws.com/doc/2011-06-15/
// AssumeRole...Response"` in Go); serde/quick-xml cannot express that on the struct, so it is injected here for the same set of
// root elements. S3 clients refuse an STS response without it.
pub fn add_stsxmlns(text: &str) -> std::borrow::Cow<'_, str> {
    const STS_ROOTS: &[&str] = &[
        "AssumeRoleResponse", "AssumeRoleWithWebIdentityResponse", "AssumeRoleWithClientGrantsResponse",
        "AssumeRoleWithLDAPIdentityResponse", "AssumeRoleWithCertificateResponse", "AssumeRoleWithCustomTokenResponse", "ErrorResponse",
    ];
    let Some(rest) = text.strip_prefix('<') else {
        return std::borrow::Cow::Borrowed(text);
    };
    let end = rest.find(['>', ' ', '/']).unwrap_or(rest.len());
    let name = &rest[..end];
    if STS_ROOTS.contains(&name) && !rest[end..].starts_with(" xmlns") {
        return std::borrow::Cow::Owned(format!("<{} xmlns=\"https://sts.amazonaws.com/doc/2011-06-15/\"{}", name, &rest[end..]));
    }
    std::borrow::Cow::Borrowed(text)
}
