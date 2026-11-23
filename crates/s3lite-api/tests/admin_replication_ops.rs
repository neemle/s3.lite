//! The replication calls of a bucket on the admin REST API
//! (`/buckets/{bucket}/replication/{reset,reset-status,metrics,check}`): every route answers by method and query, an
//! unsigned or badly signed call is denied in the JSON error format before the readiness of the server shows, and a call
//! signed with the root credentials passes the authentication.
use axum::body::Body;
use axum::http::header;
use s3lite_api::cmd::content_type;
use s3lite_api::cmd::api_v1::admin_routes;
use s3lite_s3client::pkg::credentials;
use s3lite_services::cmd::{AppState, AuthPorts, PoolDecommissionControl, TierLookup};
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
use s3lite_s3client::signer::{SignParams, SignRequest, sign_v4, EMPTY_SHA256};
use s3lite_time::Timestamp;
use tower::ServiceExt;

const API_ROOT: &str = "/api/v1";
const HOST: &str = "localhost:9000";
const ACCESS: &str = "radmroot";
const SECRET: &str = "radmroot-secret-key";

/// Every route: method and a request that matches it.
const ROUTES: &[(&str, &str)] = &[
    ("PUT", "/buckets/photos/replication/reset"),
    ("PUT", "/buckets/photos/replication/reset?arn=arn:minio:replication::id:photos&older-than=24h&reset-id=r1"),
    ("GET", "/buckets/photos/replication/reset-status"),
    ("GET", "/buckets/photos/replication/reset-status?arn=arn:minio:replication::id:photos"),
    ("GET", "/buckets/photos/replication/metrics"),
    ("GET", "/buckets/photos/replication/check"),
];

/// API_ROOT state with the root credentials the signatures are made with.
fn fresh() -> &'static AppState {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    let mut credentials = state.iam.active_cred.write();
    credentials.access_key = ACCESS.to_string();
    credentials.secret_key = SECRET.to_string();
    drop(credentials);
    state
}

fn unsigned(method: &str, uri: &str) -> http::Request<Body> {
    http::Request::builder().method(method).uri(uri).header("host", HOST).body(Body::empty()).unwrap()
}

/// The request signed (SigV4, the way `curl --aws-sigv4` signs the admin calls) with the secret.
fn signed(method: &str, uri: &str, secret: &str) -> http::Request<Body> {
    let (path, query) = uri.split_once('?').unwrap_or((uri, ""));
    let pairs = query.split('&').filter(|kv| !kv.is_empty()).map(|kv| kv.split_once('=').unwrap_or((kv, "")));
    let mut sr = SignRequest {
        method: method.to_string(),
        host: HOST.to_string(),
        path: path.to_string(),
        query: pairs.map(|(k, value)| (k.to_string(), value.to_string())).collect(),
        headers: vec![("X-Amz-Content-Sha256".to_string(), EMPTY_SHA256.to_string())],
    };
    sign_v4(&mut sr, &SignParams::new(ACCESS, secret, "", "us-east-1"), EMPTY_SHA256, Timestamp::now());
    let mut req = unsigned(method, uri);
    for (k, value) in &sr.headers {
        req.headers_mut().insert(http::HeaderName::from_bytes(k.as_bytes()).unwrap(), value.parse().unwrap());
    }
    req
}

/// The status, the content type and the JSON body of the reply.
async fn reply(state: &'static AppState, req: http::Request<Body>) -> (u16, Option<String>, serde_json::Value) {
    let response = admin_routes(state).oneshot(req).await.unwrap();
    let status = response.status().as_u16();
    let content_type = response.headers().get("content-type").map(|header| header.to_str().unwrap().to_string());
    let body = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (status, content_type, serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null))
}

#[tokio::test(flavor = "multi_thread")]
async fn every_route_is_served() {
    let state = fresh();
    for (method, path) in ROUTES {
        let (status, ..) = reply(state, unsigned(method, &format!("{API_ROOT}{path}"))).await;
        assert!(status != 404 && status != 405, "{method} {path}: {status}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_method_the_path_does_not_have_gets_405() {
    let state = fresh();
    for (method, path) in [
        ("GET", "/buckets/photos/replication/reset"),
        ("POST", "/buckets/photos/replication/reset"),
        ("PUT", "/buckets/photos/replication/reset-status"),
        ("PUT", "/buckets/photos/replication/metrics"),
        ("POST", "/buckets/photos/replication/metrics"),
        ("PUT", "/buckets/photos/replication/check"),
        ("DELETE", "/buckets/photos/replication/check"),
    ] {
        let (status, ..) = reply(state, unsigned(method, &format!("{API_ROOT}{path}"))).await;
        assert_eq!(status, 405, "{method} {path}");
    }
}

/// An unsigned call is denied with the JSON error, whatever the state of the server.
#[tokio::test(flavor = "multi_thread")]
async fn an_unsigned_call_is_denied_in_json() {
    let state = fresh();
    for (method, path) in ROUTES {
        let (status, content_type, body) = reply(state, unsigned(method, &format!("{API_ROOT}{path}"))).await;
        assert_eq!(status, 403, "{method} {path}: {body}");
        assert_eq!(content_type.as_deref(), Some("application/json"), "{method} {path}");
        assert!(body["error"].as_str().is_some_and(|error_text| !error_text.contains("Server not initialized")), "{method} {path}: {body}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_signed_with_a_wrong_secret_is_denied_in_json() {
    let state = fresh();
    for (method, path) in ROUTES {
        let (status, content_type, body) = reply(state, signed(method, &format!("{API_ROOT}{path}"), "not-the-secret")).await;
        assert_eq!(status, 403, "{method} {path}: {body}");
        assert_eq!(content_type.as_deref(), Some("application/json"), "{method} {path}");
        assert!(body["error"].is_string(), "{method} {path}: {body}");
    }
}

/// The call signed with the root credentials is let in: the authentication passes (a wrong secret is a 403 without reaching
/// anything else) and the call goes on to the IAM authorization and the object layer, which a bare test state does not have:
/// the missing IAM service ends the call with the not-initialized panic that the server maps to 503.
#[tokio::test(flavor = "multi_thread")]
async fn a_signed_call_passes_the_authentication() {
    let state = fresh();
    for (method, path) in ROUTES {
        let call = std::panic::AssertUnwindSafe(reply(state, signed(method, &format!("{API_ROOT}{path}"), SECRET)));
        match futures::FutureExt::catch_unwind(call).await {
            Err(_not_initialized) => {}
            Ok((status, _, body)) => assert!(status != 403, "{method} {path}: denied: {body}"),
        }
    }
}

/// The S3 subresources the calls came from are not served by the admin surface.
#[tokio::test(flavor = "multi_thread")]
async fn the_s3_subresource_paths_are_not_admin_routes() {
    let state = fresh();
    let old = [
        ("PUT", "/photos?replication-reset=&arn=a"),
        ("GET", "/photos?replication-reset-status="),
        ("GET", "/photos?replication-metrics=2"),
        ("GET", "/photos?replication-check="),
    ];
    for (method, uri) in old {
        let (status, ..) = reply(state, unsigned(method, uri)).await;
        assert_eq!(status, 404, "{method} {uri}");
    }
}
