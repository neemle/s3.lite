//! The metrics endpoints: a scrape needs a prometheus token of an allowed user unless the endpoints are public, and the
//! v3 paths list and serve the metric groups below them.
use super::server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use crate::cmd::{content_type, metrics_router, scrape};
use s3lite_policy::domain::policy;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{PoolDecommissionControl, TierLookup};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use axum::body::Body;
use tower::ServiceExt;

struct Scrape {
    status: u16,
    content_type: String,
    body: String,
}

async fn get(router: &axum::Router, path: &str, token: Option<&str>) -> Scrape {
    let mut request = http::Request::builder().uri(path);
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let response = router.clone().oneshot(request.body(Body::empty()).unwrap()).await.unwrap();
    let (parts, body) = response.into_parts();
    let content_type = parts.headers.get("content-type").and_then(|value| value.to_str().ok()).unwrap_or_default().to_string();
    Scrape { status: parts.status.as_u16(), content_type, body: String::from_utf8_lossy(&axum::body::to_bytes(body, 64 << 20).await.unwrap()).into_owned() }
}

fn prometheus_token(access_key: &str, secret_key: &str, issuer: &str) -> String {
    let expiry = (std::time::SystemTime::now() + std::time::Duration::from_secs(3600)).duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let claims = serde_json::json!({ "exp": expiry, "sub": access_key, "accessKey": access_key, "iss": issuer });
    jsonwebtoken::encode(&jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS512), &claims, &jsonwebtoken::EncodingKey::from_secret(secret_key.as_bytes())).unwrap()
}

const V2_PATHS: [&str; 5] = [
    "/minio/prometheus/metrics",
    "/minio/v2/metrics/cluster",
    "/minio/v2/metrics/bucket",
    "/minio/v2/metrics/node",
    "/minio/v2/metrics/resource",
];

#[tokio::test(flavor = "multi_thread")]
async fn a_scrape_needs_a_prometheus_token_of_a_user_who_may_scrape() {
    let server = TestServer::start("metrics-jwt").await;
    let router = metrics_router(server.app);
    for path in V2_PATHS {
        assert_eq!(get(&router, path, None).await.status, 403, "{path} without a token");
        assert_eq!(get(&router, path, Some("not.a.token")).await.status, 403, "{path} with a bad token");
    }
    let wrong_issuer = prometheus_token(ROOT_ACCESS_KEY, ROOT_SECRET_KEY, "someone");
    assert_eq!(get(&router, V2_PATHS[1], Some(&wrong_issuer)).await.status, 403);
    let wrong_secret = prometheus_token(ROOT_ACCESS_KEY, "not-the-secret-key", "prometheus");
    assert_eq!(get(&router, V2_PATHS[1], Some(&wrong_secret)).await.status, 403);
    let token = prometheus_token(ROOT_ACCESS_KEY, ROOT_SECRET_KEY, "prometheus");
    for path in V2_PATHS {
        let scrape = get(&router, path, Some(&token)).await;
        assert_eq!(scrape.status, 200, "{path}: {}", scrape.body);
        assert!(scrape.content_type.starts_with("text/plain"), "{path}: {}", scrape.content_type);
    }

    let created = server.put("/api/v1/users/scraper", r#"{"secretKey":"scraper-secret-1","status":"enabled"}"#).await;
    assert_eq!(created.status, 200);
    let unknown = prometheus_token("nobody", "nobody-secret-12", "prometheus");
    assert_eq!(get(&router, V2_PATHS[1], Some(&unknown)).await.status, 403, "a user that does not exist");
    let user = prometheus_token("scraper", "scraper-secret-1", "prometheus");
    assert_eq!(get(&router, V2_PATHS[1], Some(&user)).await.status, 403, "a user without the prometheus action");
    let policy = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["admin:Prometheus"],"Resource":["arn:aws:s3:::*"]}]}"#;
    assert_eq!(server.put("/api/v1/policies/scrape", policy).await.status, 200);
    assert_eq!(server.put("/api/v1/policy-mappings?policyName=scrape&userOrGroup=scraper&isGroup=false", "").await.status, 200);
    assert_eq!(get(&router, V2_PATHS[1], Some(&user)).await.status, 200, "a user with the prometheus action");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_v3_paths_list_and_serve_the_metric_groups() {
    let server = TestServer::start("metrics-v3").await;
    let router = metrics_router(server.app);
    let token = prometheus_token(ROOT_ACCESS_KEY, ROOT_SECRET_KEY, "prometheus");
    let scrape = |path: &'static str| {
        let router = router.clone();
        let token = token.clone();
        async move { get(&router, path, Some(&token)).await }
    };
    let root = scrape("/minio/metrics/v3").await;
    assert_eq!(root.status, 200, "{}", root.body);
    assert_eq!(scrape("/minio/metrics/v3/nosuchgroup").await.status, 404);
    let listed = scrape("/minio/metrics/v3/system?list").await;
    assert_eq!(listed.status, 200, "{}", listed.body);
    assert!(listed.body.starts_with("| Name | Type | Help | Labels |"), "{}", listed.body);
    let drives = scrape("/minio/metrics/v3/system/drive").await;
    assert_eq!(drives.status, 200, "{}", drives.body);
    assert!(drives.body.contains("# TYPE "), "{}", drives.body);
    assert_eq!(scrape("/minio/metrics/v3/bucket/api/docs").await.status, 200, "a bucket path names its bucket");
    assert_eq!(scrape("/minio/metrics/v3/bucket/nosuchgroup/docs?list").await.status, 404);
}
