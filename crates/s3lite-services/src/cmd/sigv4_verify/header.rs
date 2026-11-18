//! A request signed in its `Authorization` header (SigV4): the check of the header, the scope, the signed headers, the date and
//! the signature, over the head of the request as plain data.
use super::super::*;
use super::Verdict;
use super::credentials::check_key_valid;
use super::region::region_matches;
use crate::internal::auth;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_urlkit as url;
use s3s_sigv4::{AmzDate, AuthorizationV4, CredentialV4, ParseAuthorizationError};
use sha2::{Digest, Sha256};
use std::time::UNIX_EPOCH;
use subtle::ConstantTimeEq;

const ALGORITHM: &str = "AWS4-HMAC-SHA256";
const SHA256_HEADER: &str = "x-amz-content-sha256";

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
        Ok((cred, owner)) => (cred, owner, ErrNone),
        Err(code) => (auth::Credentials::default(), false, code),
    }
}

async fn verify(auth: &AuthCtx<'_>, ctx: &Ctx, head: &ReqHead, (scope, payload): (Scope<'_>, Payload<'_>)) -> Verdict<(auth::Credentials, bool)> {
    let payload_hash = payload_hash(head, payload)?;
    let authz = parse_authorization(head)?;
    check_scope(&authz.credential, scope)?;
    let headers = signed_headers(head, &authz.signed_headers)?;
    let (cred, owner, code) = check_key_valid(auth, ctx, &head.session_token(), authz.credential.access_key_id).await;
    if code != ErrNone {
        return Err(code);
    }
    let date = request_date(head, &authz.credential)?;
    Signed { head, authz: &authz, headers: &headers, payload_hash: &payload_hash, date: &date }.check(&cred.SecretKey)?;
    Ok((cred, owner))
}

/// The payload hash the canonical request carries.
fn payload_hash(head: &ReqHead, payload: Payload<'_>) -> Verdict<String> {
    match payload {
        Payload::Body(body) => Ok(hex::encode(Sha256::digest(body))),
        Payload::Declared => match head.header(SHA256_HEADER) {
            "" => Err(ErrAccessDenied),
            streaming if streaming.starts_with("STREAMING-") => Err(ErrAccessDenied),
            declared => Ok(declared.to_string()),
        },
    }
}

fn parse_authorization<'a>(head: &'a ReqHead) -> Verdict<AuthorizationV4<'a>> {
    let value = head.header("authorization");
    if !value.starts_with(ALGORITHM) {
        return Err(ErrAccessDenied);
    }
    let authz = AuthorizationV4::parse(value).map_err(|err| match err {
        ParseAuthorizationError::InvalidSignature => ErrSignatureDoesNotMatch,
        _ => ErrAuthorizationHeaderMalformed,
    })?;
    if authz.algorithm == ALGORITHM { Ok(authz) } else { Err(ErrSignatureVersionNotSupported) }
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
fn check_scope(credential: &CredentialV4<'_>, scope: Scope<'_>) -> Verdict<()> {
    if !auth::IsAccessKeyValid(credential.access_key_id) {
        return Err(ErrInvalidAccessKeyID);
    }
    if !region_matches(credential.aws_region, scope.region) {
        return Err(ErrAuthorizationHeaderMalformed);
    }
    match (credential.aws_service == scope.service, scope.service) {
        (true, _) => Ok(()),
        (false, "sts") => Err(ErrInvalidServiceSTS),
        (false, _) => Err(ErrInvalidServiceS3),
    }
}

/// The signed headers with their values, in the order of the list: `host` must be signed, a signed header must be on the
/// request, and no `x-amz-*` header may be left unsigned (it could change what the signed request does).
fn signed_headers(head: &ReqHead, names: &[&str]) -> Verdict<Vec<(String, String)>> {
    let names: Vec<String> = names.iter().map(|name| name.to_ascii_lowercase()).collect();
    if !names.iter().any(|name| name == "host") {
        return Err(ErrUnsignedHeaders);
    }
    let mut pairs = Vec::with_capacity(names.len());
    for name in &names {
        pairs.extend(header_values(head, name)?.into_iter().map(|value| (name.clone(), value)));
    }
    let amz_headers = head.headers.keys().map(|name| name.as_str()).filter(|name| name.starts_with("x-amz-") && *name != SHA256_HEADER);
    if amz_headers.into_iter().any(|name| !names.iter().any(|signed| signed == name)) {
        return Err(ErrUnsignedHeaders);
    }
    Ok(pairs)
}

/// The values of a signed header: the ones on the request, else what the server loop keeps out of the header map (the host,
/// the length) or an `Expect` it does not pass on.
fn header_values(head: &ReqHead, name: &str) -> Verdict<Vec<String>> {
    // A value that is not UTF-8 is read lossily, so its signature does not match: such a header is rejected as on AWS.
    let present: Vec<String> = head.headers.get_all(name).iter().map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned()).collect();
    match (present.is_empty(), name) {
        (false, _) => Ok(present),
        (true, "host") => Ok(vec![head.host.clone()]),
        (true, "expect") => Ok(vec!["100-continue".to_string()]),
        (true, "content-length") => Ok(vec![head.content_length.to_string()]),
        (true, _) => Err(ErrUnsignedHeaders),
    }
}

/// The date of the request (`x-amz-date`, else `Date`): it must be the date of the credential scope and within the clock skew
/// the server allows.
fn request_date(head: &ReqHead, credential: &CredentialV4<'_>) -> Verdict<AmzDate> {
    let value = [head.header("x-amz-date"), head.header("date")].into_iter().find(|value| !value.is_empty()).ok_or(ErrMissingDateHeader)?;
    let date = AmzDate::parse(value).map_err(|_| ErrMalformedDate)?;
    if date.fmt_date().as_str() != credential.date {
        return Err(ErrSignatureDoesNotMatch);
    }
    let sent = date.to_time().ok_or(ErrMalformedDate)?.as_second();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX));
    if now.abs_diff(sent) > globalMaxSkewTime.as_secs() {
        return Err(ErrRequestTimeTooSkewed);
    }
    Ok(date)
}

/// What the signature covers, as the request carries it.
struct Signed<'a> {
    head: &'a ReqHead,
    authz: &'a AuthorizationV4<'a>,
    headers: &'a [(String, String)],
    payload_hash: &'a str,
    date: &'a AmzDate,
}

impl Signed<'_> {
    /// The canonical request: the method, the decoded path (encoded again by the canonicalization), the query, the signed
    /// headers and the payload hash.
    fn canonical_request(&self) -> String {
        let path = url::ParseRequestURI(&self.head.target).map(|target| target.Path).unwrap_or_default();
        let query: Vec<(&str, &str)> = self.head.form().0.iter().flat_map(|(key, values)| values.iter().map(move |value| (key.as_str(), value.as_str()))).collect();
        let headers: Vec<(&str, &str)> = self.headers.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
        s3s_sigv4::create_canonical_request(self.head.method.as_str(), &path, &query, &headers, s3s_sigv4::Payload::SingleChunk(self.payload_hash))
    }

    /// Checks the signature of the header against the secret key of the account.
    fn check(&self, secret_key: &str) -> Verdict<()> {
        let CredentialV4 { aws_region: region, aws_service: service, .. } = self.authz.credential;
        let to_sign = s3s_sigv4::create_string_to_sign(&self.canonical_request(), self.date, region, service);
        let signature = s3s_sigv4::calculate_signature(&to_sign, secret_key, self.date, region, service);
        if bool::from(signature.as_bytes().ct_eq(self.authz.signature.as_bytes())) { Ok(()) } else { Err(ErrSignatureDoesNotMatch) }
    }
}
