//! The management surfaces (admin, STS) as axum routers: routing by method, path and query patterns as the old mux
//! routers did, the fallbacks for what no route serves, and the claim of the STS surface on the shared root path.
use axum::body::Body;
use s3lite_api::cmd::rest_kit::routes::RouteReq;
use s3lite_api::cmd::sts_routes;
use s3lite_api::cmd::api_v1::admin_routes;
use s3lite_services::cmd::{AppState, PoolDecommissionControl, TierLookup};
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
use tower::ServiceExt;

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

async fn send(router: axum::Router, method: &str, uri: &str) -> u16 {
    let req = http::Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
    router.oneshot(req).await.unwrap().status().as_u16()
}

#[tokio::test(flavor = "multi_thread")]
async fn admin_routes_answer_by_method_and_query() {
    let router = || admin_routes(fresh());
    // served: the handler answers (no object layer yet, or no credentials), never the router
    for (method, uri) in [("GET", "/api/v1/info"), ("POST", "/api/v1/service/restart"), ("POST", "/api/v1/service/restart?dry-run=true")] {
        let status = send(router(), method, uri).await;
        assert!(status != 404 && status != 405, "{method} {uri}: {status}");
    }
    assert_eq!(send(router(), "DELETE", "/api/v1/info").await, 405, "known path, other method");
    assert_eq!(send(router(), "GET", "/minio/admin/v3/nothing-here").await, 404, "unknown path");
    // the route needs its query: without it the path does not serve the request
    assert_eq!(send(router(), "GET", "/api/v1/config/help").await, 404, "query pattern missing");
}

#[test]
fn sts_surface_claims_only_its_requests() {
    let (_router, claim) = sts_routes(fresh());
    let head = |method: &str, uri: &str, ctype: &str| {
        let mut test_uri = http::Request::builder().method(method).uri(uri);
        if !ctype.is_empty() {
            test_uri = test_uri.header("content-type", ctype);
        }
        let (parts, _) = test_uri.body(()).unwrap().into_parts();
        claim.matches(&RouteReq { method: &parts.method, uri: &parts.uri, headers: &parts.headers })
    };
    assert!(head("POST", "/", "application/x-www-form-urlencoded"), "AssumeRoleWithSSO: a form without query");
    assert!(head("POST", "/?Action=AssumeRoleWithCertificate&Version=2011-06-15", ""), "certificate login: query only");
    assert!(!head("GET", "/", "application/x-www-form-urlencoded"), "ListBuckets is S3");
    assert!(!head("POST", "/bucket", "application/x-www-form-urlencoded"), "a bucket path is S3");
    assert!(!head("POST", "/", "multipart/form-data"), "no form, no query");
}
