//! The region of a SigV4 signature against the region of the site.
use super::super::*;
use crate::cmd::ReqHead;
use s3s_sigv4::{AuthorizationV4, CredentialV4};


/// The region of a credential scope (`<access key>/<date>/<region>/<service>/aws4_request`); None when it does not parse.
pub fn credential_region(credential: &str) -> Option<String> {
    CredentialV4::parse(credential).ok().map(|credential| credential.aws_region.to_string())
}

/// The region of the credential scope a request is signed for, in its `Authorization` header or in its presigned query. None
/// for a request without a SigV4 signature or one that does not parse (the verification of the signature reports that).
pub fn signed_region(head: &ReqHead) -> Option<String> {
    let authorization = head.header("authorization");
    if authorization.starts_with("AWS4-HMAC-SHA256") {
        return AuthorizationV4::parse(authorization).ok().map(|authz| authz.credential.aws_region.to_string());
    }
    Some(head.form().get_value("X-Amz-Credential")).filter(|credential| !credential.is_empty()).and_then(|credential| credential_region(&credential))
}
