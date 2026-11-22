//! The region of a SigV4 signature against the region of the site.
use s3lite_service_core::cmd::GLOBAL_SRV_DEFAULT_REGION;
use s3lite_service_core::cmd::ReqHead;
use s3s_sigv4::{AuthorizationV4, CredentialV4};

/// Whether the region of a request is the one of the site. A site without region takes any, and the old clients that sign
/// for "US" mean the default region.
pub fn region_matches(request_region: &str, site_region: &str) -> bool {
    let alias = |region: &str| if region == "US" { GLOBAL_SRV_DEFAULT_REGION.to_string() } else { region.to_string() };
    site_region.is_empty() || alias(request_region) == alias(site_region)
}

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
