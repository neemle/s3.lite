//! Items lowered out of `cmd/sigv4_verify/header` so that the crates form a DAG (services split, phase A).

use subtle::ConstantTimeEq;
use sha2::Digest;
use s3lite_types::reloc::api_errors::APIErrorCode;
use crate::cmd::AuthCtx;
use s3lite_types::reloc::api_errors::ERR_ACCESS_DENIED;
use s3lite_types::reloc::api_errors::ERR_AUTHORIZATION_HEADER_MALFORMED;
use s3lite_types::reloc::api_errors::ERR_INVALID_ACCESS_KEY_ID;
use s3lite_types::reloc::api_errors::ERR_INVALID_SERVICE_S3;
use s3lite_types::reloc::api_errors::ERR_INVALID_SERVICE_STS;
use s3lite_types::reloc::api_errors::ERR_MALFORMED_DATE;
use s3lite_types::reloc::api_errors::ERR_MISSING_DATE_HEADER;
use s3lite_types::reloc::api_errors::ERR_NONE;
use s3lite_types::reloc::api_errors::ERR_REQUEST_TIME_TOO_SKEWED;
use s3lite_types::reloc::api_errors::ERR_SIGNATURE_DOES_NOT_MATCH;
use s3lite_types::reloc::api_errors::ERR_SIGNATURE_VERSION_NOT_SUPPORTED;
use s3lite_types::reloc::api_errors::ERR_UNSIGNED_HEADERS;
use crate::cmd::GLOBAL_MAX_SKEW_TIME;
use crate::cmd::ReqHead;
use std::time::SystemTime;
use crate::cmd::Verdict;
use crate::cmd::check_key_valid;
use crate::cmd::region_matches;
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_urlkit as url;
use s3s_sigv4::AmzDate;
use s3s_sigv4::AuthorizationV4;
use s3s_sigv4::CredentialV4;
use s3s_sigv4::ParseAuthorizationError;
use sha2::Sha256;
use std::time::UNIX_EPOCH;

pub(crate) const ALGORITHM: &str = "AWS4-HMAC-SHA256";

pub(crate) const SHA256_HEADER: &str = "x-amz-content-sha256";

/// The scope a request must be signed for: the service of its credential scope and the region of the site (empty: any).
#[derive(Clone, Copy)]
pub struct Scope<'a> {
    pub service: &'static str,
    pub region: &'a str,
}

/// Where the payload hash of the canonical request comes from.
#[derive(Clone, Copy)]
pub enum Payload<'a> {
    /// The value the client declared in `x-amz-content-sha256` (the header is required; a streaming one is refused).
    Declared,
    /// The body of the request, already read: the hash is its SHA-256.
    Body(&'a [u8]),
}

/// Verifies a request signed in its `Authorization` header: the credentials of the access key (with the checks of their
/// session token and claims), whether they are the owner, and the API error code (`ErrNone` when the signature is right).
/// A request without an `AWS4-HMAC-SHA256` authorization is `ErrAccessDenied`.
pub async fn verify_header_v4(auth: &AuthCtx<'_>, ctx: &Ctx, head: &ReqHead, what: (Scope<'_>, Payload<'_>)) -> (auth::Credentials, bool, APIErrorCode) {
    match verify(auth, ctx, head, what).await {
        Ok((cred, owner)) => (cred, owner, ERR_NONE),
        Err(code) => (auth::Credentials::default(), false, code),
    }
}

pub async fn verify(auth: &AuthCtx<'_>, ctx: &Ctx, head: &ReqHead, (scope, payload): (Scope<'_>, Payload<'_>)) -> Verdict<(auth::Credentials, bool)> {
    let payload_hash = payload_hash(head, payload)?;
    let authz = parse_authorization(head)?;
    check_scope(&authz.credential, scope)?;
    let headers = signed_headers(head, &authz.signed_headers)?;
    let (cred, owner, code) = check_key_valid(auth, ctx, &head.session_token(), authz.credential.access_key_id).await;
    if code != ERR_NONE {
        return Err(code);
    }
    let date = request_date(head, &authz.credential)?;
    Signed { head, authz: &authz, headers: &headers, payload_hash: &payload_hash, date: &date }.check(&cred.secret_key)?;
    Ok((cred, owner))
}

/// The payload hash the canonical request carries.
pub(crate) fn payload_hash(head: &ReqHead, payload: Payload<'_>) -> Verdict<String> {
    match payload {
        Payload::Body(body) => Ok(hex::encode(Sha256::digest(body))),
        Payload::Declared => match head.header(SHA256_HEADER) {
            "" => Err(ERR_ACCESS_DENIED),
            streaming if streaming.starts_with("STREAMING-") => Err(ERR_ACCESS_DENIED),
            declared => Ok(declared.to_string()),
        },
    }
}

pub(crate) fn parse_authorization<'a>(head: &'a ReqHead) -> Verdict<AuthorizationV4<'a>> {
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

/// The access key, the region and the service of the credential scope.
pub(crate) fn check_scope(credential: &CredentialV4<'_>, scope: Scope<'_>) -> Verdict<()> {
    if !auth::is_access_key_valid(credential.access_key_id) {
        return Err(ERR_INVALID_ACCESS_KEY_ID);
    }
    if !region_matches(credential.aws_region, scope.region) {
        return Err(ERR_AUTHORIZATION_HEADER_MALFORMED);
    }
    match (credential.aws_service == scope.service, scope.service) {
        (true, _) => Ok(()),
        (false, "sts") => Err(ERR_INVALID_SERVICE_STS),
        (false, _) => Err(ERR_INVALID_SERVICE_S3),
    }
}

/// The signed headers with their values, in the order of the list: `host` must be signed, a signed header must be on the
/// request, and no `x-amz-*` header may be left unsigned (it could change what the signed request does).
pub(crate) fn signed_headers(head: &ReqHead, names: &[&str]) -> Verdict<Vec<(String, String)>> {
    let names: Vec<String> = names.iter().map(|name| name.to_ascii_lowercase()).collect();
    if !names.iter().any(|name| name == "host") {
        return Err(ERR_UNSIGNED_HEADERS);
    }
    let mut pairs = Vec::with_capacity(names.len());
    for name in &names {
        pairs.extend(header_values(head, name)?.into_iter().map(|value| (name.clone(), value)));
    }
    let amz_headers = head.headers.keys().map(|name| name.as_str()).filter(|name| name.starts_with("x-amz-") && *name != SHA256_HEADER);
    if amz_headers.into_iter().any(|name| !names.iter().any(|signed| signed == name)) {
        return Err(ERR_UNSIGNED_HEADERS);
    }
    Ok(pairs)
}

/// The values of a signed header: the ones on the request, else what the server loop keeps out of the header map (the host,
/// the length) or an `Expect` it does not pass on.
pub(crate) fn header_values(head: &ReqHead, name: &str) -> Verdict<Vec<String>> {
    // A value that is not UTF-8 is read lossily, so its signature does not match: such a header is rejected as on AWS.
    let present: Vec<String> = head.headers.get_all(name).iter().map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned()).collect();
    match (present.is_empty(), name) {
        (false, _) => Ok(present),
        (true, "host") => Ok(vec![head.host.clone()]),
        (true, "expect") => Ok(vec!["100-continue".to_string()]),
        (true, "content-length") => Ok(vec![head.content_length.to_string()]),
        (true, _) => Err(ERR_UNSIGNED_HEADERS),
    }
}

/// The date of the request (`x-amz-date`, else `Date`): it must be the date of the credential scope and within the clock skew
/// the server allows.
pub(crate) fn request_date(head: &ReqHead, credential: &CredentialV4<'_>) -> Verdict<AmzDate> {
    let value = [head.header("x-amz-date"), head.header("date")].into_iter().find(|value| !value.is_empty()).ok_or(ERR_MISSING_DATE_HEADER)?;
    let date = AmzDate::parse(value).map_err(|_| ERR_MALFORMED_DATE)?;
    if date.fmt_date().as_str() != credential.date {
        return Err(ERR_SIGNATURE_DOES_NOT_MATCH);
    }
    let sent = date.to_time().ok_or(ERR_MALFORMED_DATE)?.as_second();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX));
    if now.abs_diff(sent) > GLOBAL_MAX_SKEW_TIME.as_secs() {
        return Err(ERR_REQUEST_TIME_TOO_SKEWED);
    }
    Ok(date)
}

/// What the signature covers, as the request carries it.
pub(crate) struct Signed<'a> {
    pub head: &'a ReqHead,
    pub authz: &'a AuthorizationV4<'a>,
    pub headers: &'a [(String, String)],
    pub payload_hash: &'a str,
    pub date: &'a AmzDate,
}

impl Signed<'_> {
    /// The canonical request: the method, the decoded path (encoded again by the canonicalization), the query, the signed
    /// headers and the payload hash.
    pub(crate) fn canonical_request(&self) -> String {
        let path = url::parse_request_uri(&self.head.target).map(|target| target.path).unwrap_or_default();
        let query: Vec<(&str, &str)> = self.head.form().0.iter().flat_map(|(key, values)| values.iter().map(move |value| (key.as_str(), value.as_str()))).collect();
        let headers: Vec<(&str, &str)> = self.headers.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
        s3s_sigv4::create_canonical_request(self.head.method.as_str(), &path, &query, &headers, s3s_sigv4::Payload::SingleChunk(self.payload_hash))
    }

    /// Checks the signature of the header against the secret key of the account.
    pub(crate) fn check(&self, secret_key: &str) -> Verdict<()> {
        let CredentialV4 { aws_region: region, aws_service: service, .. } = self.authz.credential;
        let to_sign = s3s_sigv4::create_string_to_sign(&self.canonical_request(), self.date, region, service);
        let signature = s3s_sigv4::calculate_signature(&to_sign, secret_key, self.date, region, service);
        if bool::from(signature.as_bytes().ct_eq(self.authz.signature.as_bytes())) { Ok(()) } else { Err(ERR_SIGNATURE_DOES_NOT_MATCH) }
    }
}
