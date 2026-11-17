//! The management surfaces (admin, KMS, STS) as axum routers: routing by method, path and query patterns as the old mux
//! routers did, the fallbacks for what no route serves, and the claim of the STS surface on the shared root path.
use axum::body::Body;
use s3lite_api::cmd::rest_kit::routes::RouteReq;
use s3lite_api::cmd::*;
use tower::ServiceExt;

async fn send(router: axum::Router, method: &str, uri: &str) -> u16 {
    let req = http::Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
    router.oneshot(req).await.unwrap().status().as_u16()
}

#[tokio::test(flavor = "multi_thread")]
async fn admin_routes_answer_by_method_and_query() {
    let router = || adminRoutes(app(), true);
    // served: the handler answers (no object layer yet, or no credentials), never the router
    for (m, uri) in [("GET", "/minio/admin/v3/info"), ("POST", "/minio/admin/v3/service?action=restart"), ("POST", "/minio/admin/v3/service?action=restart&type=2")] {
        let status = send(router(), m, uri).await;
        assert!(status != 404 && status != 405, "{m} {uri}: {status}");
    }
    assert_eq!(send(router(), "DELETE", "/minio/admin/v3/info").await, 405, "known path, other method");
    assert_eq!(send(router(), "GET", "/minio/admin/v3/nothing-here").await, 404, "unknown path");
    // the route needs its query: without it the path does not serve the request
    assert_eq!(send(router(), "GET", "/minio/admin/v3/get-config-kv").await, 404, "query pattern missing");
}

#[tokio::test(flavor = "multi_thread")]
async fn kms_routes_answer_by_method() {
    let router = || kmsRoutes(app());
    assert!(send(router(), "GET", "/minio/kms/v1/version").await != 404);
    assert_eq!(send(router(), "POST", "/minio/kms/v1/version").await, 405);
    assert_eq!(send(router(), "GET", "/minio/kms/v1/none").await, 404);
}

#[test]
fn sts_surface_claims_only_its_requests() {
    let (_router, claim) = stsRoutes(app());
    let head = |method: &str, uri: &str, ctype: &str| {
        let mut b = http::Request::builder().method(method).uri(uri);
        if !ctype.is_empty() {
            b = b.header("content-type", ctype);
        }
        let (parts, _) = b.body(()).unwrap().into_parts();
        claim.matches(&RouteReq { method: &parts.method, uri: &parts.uri, headers: &parts.headers })
    };
    assert!(head("POST", "/", "application/x-www-form-urlencoded"), "AssumeRoleWithSSO: a form without query");
    assert!(head("POST", "/?Action=AssumeRoleWithCertificate&Version=2011-06-15", ""), "certificate login: query only");
    assert!(!head("GET", "/", "application/x-www-form-urlencoded"), "ListBuckets is S3");
    assert!(!head("POST", "/bucket", "application/x-www-form-urlencoded"), "a bucket path is S3");
    assert!(!head("POST", "/", "multipart/form-data"), "no form, no query");
}

/// A native handler answers in the JSON error format of administration (here: no object layer yet).
#[tokio::test(flavor = "multi_thread")]
async fn kms_native_handlers_answer_json_errors() {
    let req = http::Request::builder().method("GET").uri("/minio/kms/v1/status").body(Body::empty()).unwrap();
    let resp = kmsRoutes(app()).oneshot(req).await.unwrap();
    assert_eq!(resp.status().as_u16(), 503);
    assert_eq!(resp.headers().get("content-type").map(|v| v.to_str().unwrap()), Some("application/json"));
    assert!(resp.headers().contains_key("x-amz-request-id"), "standard headers");
    let body = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    let text = String::from_utf8_lossy(&body);
    assert!(text.contains("XMinioServerNotInitialized"), "{text}");
}
