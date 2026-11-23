//! Who may scrape the metrics: a bearer token issued for prometheus, signed with the secret of its user, whose user IAM
//! allows to scrape.
use anyhow::Result;
use crate::support::node;
use s3lite_metrics::metrics::metrics_authorize;
use s3lite_service_core::cmd::AuthCtx;
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_testkit::services_server::TestServer;
use s3lite_types::reloc::api_errors::APIError;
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
use http::{HeaderMap, Method, Uri};
use s3lite_ctx::Ctx;
use s3lite_testkit::services_server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY};
use serde_json::json;

const SCRAPE_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["admin:Prometheus"],"Resource":["arn:aws:s3:::*"]}]}"#;

fn token(secret: &str, claims: serde_json::Value) -> String {
    jsonwebtoken::encode(&jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS512), &claims, &jsonwebtoken::EncodingKey::from_secret(secret.as_bytes())).unwrap()
}

fn prometheus_token(access_key: &str, secret: &str) -> String {
    let expiry = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + 3_600;
    token(secret, json!({"sub": access_key, "accessKey": access_key, "iss": "prometheus", "exp": expiry}))
}

fn head(bearer: Option<&str>) -> ReqHead {
    let mut headers = HeaderMap::new();
    if let Some(bearer) = bearer {
        headers.insert("authorization", format!("Bearer {bearer}").parse().unwrap());
    }
    ReqHead::new(&Method::GET, &"/minio/v2/metrics/cluster".parse::<Uri>().unwrap(), &headers, "10.0.0.7:5000", false)
}

async fn authorize(server: &TestServer, bearer: Option<&str>) -> Result<(), APIError> {
    metrics_authorize(&AuthCtx::of(server.app), &Ctx::background(), &head(bearer)).await
}

fn assert_denied(outcome: Result<(), APIError>, why: &str) {
    let error = outcome.expect_err(why);
    assert_eq!(error.http_status_code, 403, "{why}: {}", error.code);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_root_user_scrapes_with_a_prometheus_token_signed_with_its_secret() {
    let server = node("metrics-auth-root").await;
    let bearer = prometheus_token(ROOT_ACCESS_KEY, ROOT_SECRET_KEY);
    authorize(&server, Some(&bearer)).await.expect("the root user may scrape");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_without_a_token_is_denied() {
    let server = node("metrics-auth-none").await;
    assert_denied(authorize(&server, None).await, "no token");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_that_does_not_come_from_prometheus_is_denied() {
    let server = node("metrics-auth-issuer").await;
    let expiry = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + 3_600;
    for claims in [json!({"sub": ROOT_ACCESS_KEY, "accessKey": ROOT_ACCESS_KEY, "iss": "minio", "exp": expiry}), json!({"sub": ROOT_ACCESS_KEY, "accessKey": ROOT_ACCESS_KEY, "exp": expiry})] {
        assert_denied(authorize(&server, Some(&token(ROOT_SECRET_KEY, claims.clone()))).await, &claims.to_string());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_signed_with_the_wrong_secret_or_that_is_no_token_is_denied() {
    let server = node("metrics-auth-secret").await;
    assert_denied(authorize(&server, Some(&prometheus_token(ROOT_ACCESS_KEY, "not-the-root-secret"))).await, "wrong secret");
    assert_denied(authorize(&server, Some("not.a.token")).await, "garbage");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_scrapes_when_its_policy_allows_prometheus_and_not_otherwise() {
    let server = node("metrics-auth-user").await;
    let allowed = server.add_user("scraper", "scraper-secret-1", Some(SCRAPE_POLICY)).await;
    let plain = server.add_user("plainuser", "plainuser-secret-1", None).await;
    authorize(&server, Some(&prometheus_token(&allowed.access_key, &allowed.secret_key))).await.expect("the user may scrape");
    assert_denied(authorize(&server, Some(&prometheus_token(&plain.access_key, &plain.secret_key))).await, "no policy");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_of_an_unknown_user_is_denied() {
    let server = node("metrics-auth-unknown").await;
    assert_denied(authorize(&server, Some(&prometheus_token("nobody", "nobody-secret-1"))).await, "unknown user");
}
