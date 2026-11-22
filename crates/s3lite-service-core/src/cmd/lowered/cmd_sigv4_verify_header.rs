//! Items lowered out of `cmd/sigv4_verify/header` so that the crates form a DAG (services split, phase A).

use s3lite_types::reloc::api_errors::ERR_ACCESS_DENIED;
use s3lite_types::reloc::api_errors::ERR_AUTHORIZATION_HEADER_MALFORMED;
use s3lite_types::reloc::api_errors::ERR_SIGNATURE_DOES_NOT_MATCH;
use s3lite_types::reloc::api_errors::ERR_SIGNATURE_VERSION_NOT_SUPPORTED;
use crate::cmd::ReqHead;
use crate::cmd::Verdict;
use s3s_sigv4::AuthorizationV4;
use s3s_sigv4::ParseAuthorizationError;

pub const ALGORITHM: &str = "AWS4-HMAC-SHA256";

pub fn parse_authorization<'a>(head: &'a ReqHead) -> Verdict<AuthorizationV4<'a>> {
    let value = head.header("authorization");
    if !value.starts_with(ALGORITHM) {
        return Err(ERR_ACCESS_DENIED);
    }
    let authz = AuthorizationV4::parse(value).map_err(|error| match error {
        ParseAuthorizationError::InvalidSignature => ERR_SIGNATURE_DOES_NOT_MATCH,
        _ => ERR_AUTHORIZATION_HEADER_MALFORMED,
    })?;
    if authz.algorithm == ALGORITHM { Ok(authz) } else { Err(ERR_SIGNATURE_VERSION_NOT_SUPPORTED) }
}

/// The names (lowercase) of the headers a header-signed SigV4 request signed; None for any other request (a presigned one
/// included).
pub fn signed_header_names(head: &ReqHead) -> Option<Vec<String>> {
    if head.form().contains_key("X-Amz-Credential") {
        return None;
    }
    let authz = parse_authorization(head).ok()?;
    Some(authz.signed_headers.iter().map(|name| name.to_ascii_lowercase()).collect())
}
