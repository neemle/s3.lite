//! The one SigV4 verifier outside s3s (`cmd::sigv4_verify`): the admin surfaces (service `s3`, the payload hash the client
//! declares) and STS AssumeRole (service `sts`, the hash of the body). Requests are signed with the signer of the S3 client,
//! which is independent of the verifier.
use ::http::{HeaderMap, HeaderName, HeaderValue, Method, Uri};
use s3lite_ctx::Ctx;
use s3lite_s3client::signer::{SignParams, SignRequest, EMPTY_SHA256, sign_v4_with};
use s3lite_services::cmd::sigv4_verify::{Payload, Scope, signed_region, verify_header_v4};
use s3lite_iam::AuthPorts;
use s3lite_request_auth::sigv4_verify::region;
use s3lite_s3client::pkg::credentials;
use s3lite_service_core::cmd::{AppState, AuthCtx, hash};
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_types::reloc::api_errors::{
    APIErrorCode, ERR_ACCESS_DENIED, ERR_AUTHORIZATION_HEADER_MALFORMED, ERR_INVALID_SERVICE_S3,
    ERR_INVALID_SERVICE_STS, ERR_INVALID_TOKEN, ERR_NONE, ERR_REQUEST_TIME_TOO_SKEWED,
    ERR_SIGNATURE_DOES_NOT_MATCH, ERR_UNSIGNED_HEADERS,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::internal::auth;
use s3lite_time::Timestamp;

const ACCESS: &str = "sigroot";
const SECRET: &str = "sigroot-secret-key";
const HOST: &str = "localhost:9000";

fn state() -> &'static AppState {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    *state.iam.active_cred.write() = auth::Credentials { access_key: ACCESS.to_string(), secret_key: SECRET.to_string(), ..Default::default() };
    state
}

/// What a test signs: the request and who signs it, for which region and service, at which time.
struct Sign<'a> {
    method: &'a str,
    uri: &'a str,
    body: &'a [u8],
    secret: &'a str,
    region: &'a str,
    service: &'a str,
    at: Timestamp,
}

impl<'a> Sign<'a> {
    fn admin(uri: &'a str) -> Sign<'a> {
        Sign { method: "GET", uri, body: b"", secret: SECRET, region: "us-east-1", service: "s3", at: Timestamp::now() }
    }

    fn sts(body: &'a [u8]) -> Sign<'a> {
        Sign { method: "POST", uri: "/", body, secret: SECRET, region: "us-east-1", service: "sts", at: Timestamp::now() }
    }

    /// The head of the request as the server sees it: the signer's headers and the host.
    fn head(&self, extra: &[(&str, &str)]) -> ReqHead {
        let (path, query) = self.uri.split_once('?').unwrap_or((self.uri, ""));
        let pairs = query.split('&').filter(|kv| !kv.is_empty()).map(|kv| kv.split_once('=').unwrap_or((kv, "")));
        let mut request = SignRequest {
            method: self.method.to_string(),
            host: HOST.to_string(),
            path: path.to_string(),
            query: pairs.map(|(k, value)| (k.to_string(), value.to_string())).collect(),
            headers: extra.iter().map(|(k, value)| (k.to_string(), value.to_string())).collect(),
        };
        let hash = hex::encode(sha2::Sha256::digest(self.body));
        if self.service == "s3" && !request.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("x-amz-content-sha256")) {
            request.headers.push(("X-Amz-Content-Sha256".to_string(), hash.clone()));
        }
        let declared = request.header("x-amz-content-sha256").unwrap_or(&hash).to_string();
        sign_v4_with(&mut request, &SignParams::new(ACCESS, self.secret, "", self.region), self.service, &declared, self.at.clone());
        head_of(self.method, self.uri, &request.headers)
    }
}

fn head_of(method: &str, uri: &str, headers: &[(String, String)]) -> ReqHead {
    let mut map = HeaderMap::new();
    map.insert("host", HeaderValue::from_static(HOST));
    for (name, value) in headers.iter().filter(|(name, _)| !name.eq_ignore_ascii_case("host")) {
        map.append(HeaderName::from_bytes(name.to_ascii_lowercase().as_bytes()).unwrap(), HeaderValue::from_str(value).unwrap());
    }
    ReqHead::new(&Method::from_bytes(method.as_bytes()).unwrap(), &uri.parse::<Uri>().unwrap(), &map, "10.1.2.3:4567", false)
}

async fn admin(head: &ReqHead, region: &str) -> (auth::Credentials, bool, APIErrorCode) {
    let st = state();
    verify_header_v4(&AuthCtx::of(st), &Ctx::background(), head, (Scope { service: "s3", region }, Payload::Declared)).await
}

async fn sts(head: &ReqHead, body: &[u8], region: &str) -> APIErrorCode {
    let st = state();
    verify_header_v4(&AuthCtx::of(st), &Ctx::background(), head, (Scope { service: "sts", region }, Payload::Body(body))).await.2
}

use sha2::Digest as _;

#[tokio::test]
async fn an_admin_request_signed_with_the_root_secret_is_the_root_caller() {
    let (credentials, owner, code) = admin(&Sign::admin("/api/v1/info").head(&[]), "").await;
    assert_eq!((code, credentials.access_key.as_str(), owner), (ERR_NONE, ACCESS, true));
}

#[tokio::test]
async fn the_path_and_the_query_are_signed_as_the_client_encodes_them() {
    let uri = "/api/v1/buckets/a%20b/obj%2B1?prefix=a/b&x=1&x=2&empty=";
    assert_eq!(admin(&Sign::admin(uri).head(&[]), "").await.2, ERR_NONE);
    let tampered = head_of("GET", "/api/v1/buckets/a%20c/obj%2B1?prefix=a/b&x=1&x=2&empty=", &Sign::admin(uri).head(&[]).headers.iter().map(|(k, header_value)| (k.to_string(), header_value.to_str().unwrap().to_string())).collect::<Vec<_>>());
    assert_eq!(admin(&tampered, "").await.2, ERR_SIGNATURE_DOES_NOT_MATCH);
}

#[tokio::test]
async fn a_wrong_secret_or_method_or_a_tampered_header_does_not_verify() {
    let wrong = Sign { secret: "not-the-secret-1234", ..Sign::admin("/api/v1/info") };
    assert_eq!(admin(&wrong.head(&[]), "").await.2, ERR_SIGNATURE_DOES_NOT_MATCH);
    let put = Sign { method: "PUT", ..Sign::admin("/api/v1/info") }.head(&[]);
    let as_get = head_of("GET", "/api/v1/info", &put.headers.iter().map(|(k, header_value)| (k.to_string(), header_value.to_str().unwrap().to_string())).collect::<Vec<_>>());
    assert_eq!(admin(&as_get, "").await.2, ERR_SIGNATURE_DOES_NOT_MATCH);
}

#[tokio::test]
async fn what_is_not_a_header_signed_sigv4_request_is_denied() {
    let signed = Sign::admin("/api/v1/info").head(&[]);
    let headers = |drop: &str| -> Vec<(String, String)> { signed.headers.iter().filter(|(k, _)| k.as_str() != drop).map(|(k, header_value)| (k.to_string(), header_value.to_str().unwrap().to_string())).collect() };
    // anonymous, no payload hash declared
    assert_eq!(admin(&head_of("GET", "/api/v1/info", &headers("authorization")), "").await.2, ERR_ACCESS_DENIED);
    assert_eq!(admin(&head_of("GET", "/api/v1/info", &headers("x-amz-content-sha256")), "").await.2, ERR_ACCESS_DENIED);
    // SigV2 and a bearer token
    for other in ["AWS sigroot:c2lnbmF0dXJl", "Bearer abc"] {
        let mut test_headers = headers("authorization");
        test_headers.push(("Authorization".to_string(), other.to_string()));
        assert_eq!(admin(&head_of("GET", "/api/v1/info", &test_headers), "").await.2, ERR_ACCESS_DENIED, "{other}");
    }
    // a streaming payload is not a body of the admin API
    let streaming = Sign::admin("/api/v1/info").head(&[("X-Amz-Content-Sha256", "STREAMING-AWS4-HMAC-SHA256-PAYLOAD")]);
    assert_eq!(admin(&streaming, "").await.2, ERR_ACCESS_DENIED);
}

#[tokio::test]
async fn an_unsigned_amz_header_and_a_stale_clock_are_refused() {
    let signed = Sign::admin("/api/v1/info").head(&[]);
    let mut extra: Vec<(String, String)> = signed.headers.iter().map(|(k, header_value)| (k.to_string(), header_value.to_str().unwrap().to_string())).collect();
    extra.push(("x-amz-copy-source".to_string(), "/a/b".to_string()));
    assert_eq!(admin(&head_of("GET", "/api/v1/info", &extra), "").await.2, ERR_UNSIGNED_HEADERS);
    let now = Timestamp::now().timestamp();
    let late = Sign { at: Timestamp::from_unix(now - 3600, 0).unwrap(), ..Sign::admin("/api/v1/info") };
    assert_eq!(admin(&late.head(&[]), "").await.2, ERR_REQUEST_TIME_TOO_SKEWED);
    let ahead = Sign { at: Timestamp::from_unix(now + 600, 0).unwrap(), ..Sign::admin("/api/v1/info") };
    assert_eq!(admin(&ahead.head(&[]), "").await.2, ERR_NONE, "ten minutes ahead is inside the skew");
}

#[tokio::test]
async fn the_region_and_the_service_are_the_ones_the_surface_expects() {
    let head = Sign { region: "eu-west-1", ..Sign::admin("/api/v1/info") }.head(&[]);
    assert_eq!(admin(&head, "").await.2, ERR_NONE, "the admin API takes any region");
    assert_eq!(admin(&head, "us-east-1").await.2, ERR_AUTHORIZATION_HEADER_MALFORMED);
    assert_eq!(admin(&head, "eu-west-1").await.2, ERR_NONE);
    let as_sts = Sign { service: "sts", ..Sign::admin("/api/v1/info") }.head(&[("X-Amz-Content-Sha256", EMPTY_SHA256)]);
    assert_eq!(admin(&as_sts, "").await.2, ERR_INVALID_SERVICE_S3);
}

#[tokio::test]
async fn a_session_token_on_a_static_account_is_refused() {
    let head = Sign::admin("/api/v1/info").head(&[("X-Amz-Security-Token", "abc")]);
    assert_eq!(admin(&head, "").await.2, ERR_INVALID_TOKEN);
}

#[tokio::test]
async fn sts_is_signed_over_the_hash_of_the_body() {
    let body = b"Action=AssumeRole&Version=2011-06-15&DurationSeconds=900";
    let head = Sign::sts(body).head(&[]);
    assert_eq!(sts(&head, body, "us-east-1").await, ERR_NONE);
    assert_eq!(sts(&head, b"Action=AssumeRole&Version=2011-06-15&DurationSeconds=3600", "us-east-1").await, ERR_SIGNATURE_DOES_NOT_MATCH);
    assert_eq!(sts(&head, body, "eu-west-1").await, ERR_AUTHORIZATION_HEADER_MALFORMED);
    let as_s3 = Sign { service: "s3", ..Sign::sts(body) }.head(&[("X-Amz-Content-Sha256", EMPTY_SHA256)]);
    assert_eq!(sts(&as_s3, body, "").await, ERR_INVALID_SERVICE_STS);
}

#[test]
fn the_region_of_a_signature_is_read_from_the_header_and_the_presigned_query() {
    let header = Sign::admin("/api/v1/info").head(&[]);
    assert_eq!(signed_region(&header).as_deref(), Some("us-east-1"));
    let presigned = head_of("GET", "/b/k?X-Amz-Credential=AK123%2F20260101%2Fap-south-1%2Fs3%2Faws4_request", &[]);
    assert_eq!(signed_region(&presigned).as_deref(), Some("ap-south-1"));
    assert_eq!(signed_region(&head_of("GET", "/b/k", &[])), None);
}
