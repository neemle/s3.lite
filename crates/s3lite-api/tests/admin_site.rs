//! The operator calls of site replication (`/api/v1/site-replication`) as native handlers: their routes, the error they answer
//! without an object layer, the input they parse; and the gRPC service of the calls between the sites as the admin router
//! mounts it.
use axum::body::Body;
use s3lite_api::cmd::rest_kit::{AdminCall, AdminErr, RestReq};
use s3lite_api::cmd::api_v1::{action_of, status_of};
use anyhow::anyhow;
use axum::http::header;
use s3lite_api::cmd::json_body;
use s3lite_api::cmd::api_v1::admin_routes;
use s3lite_policy::domain::policy;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_services::cmd::{AppState, PoolDecommissionControl, TierLookup, err_sr_invalid_request};
use s3lite_types::prelude::Result;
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
use s3lite_api::admin_types;
use tower::ServiceExt;

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

async fn send(router: axum::Router, method: &str, uri: &str) -> axum::response::Response {
    let req = http::Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
    router.oneshot(req).await.unwrap()
}

async fn status(app: &'static AppState, method: &str, uri: &str) -> u16 {
    send(admin_routes(app), method, uri).await.status().as_u16()
}

const API_ROOT: &str = "/api/v1/site-replication";

/// Every operator route with a request that matches it.
fn routes() -> Vec<(&'static str, String)> {
    let method_paths = [
        ("PUT", ""),
        ("DELETE", ""),
        ("GET", ""),
        ("GET", "/status"),
        ("GET", "/status?buckets=true&entity=bucket&entityvalue=b"),
        ("PUT", "/edit"),
        ("PUT", "/edit?enableILMExpiryReplication=true"),
        ("POST", "/resync/start"),
        ("POST", "/resync/cancel"),
    ];
    method_paths.into_iter().map(|(method, path)| (method, format!("{API_ROOT}{path}"))).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_operator_route_is_served() {
    let state = fresh();
    for (method, uri) in routes() {
        let test_status = status(state, method, &uri).await;
        assert!(test_status != 404 && test_status != 405, "{method} {uri}: {test_status}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn other_methods_are_not_allowed() {
    let state = fresh();
    for (method, uri) in routes() {
        let other = if method == "PATCH" { "HEAD" } else { "PATCH" };
        assert_eq!(status(state, other, &uri).await, 405, "{other} {uri}");
    }
    assert_eq!(status(state, "GET", &format!("{API_ROOT}/resync/start")).await, 405);
    assert_eq!(status(state, "GET", &format!("{API_ROOT}/edit")).await, 405);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_peer_to_peer_madmin_routes_are_gone() {
    let state = fresh();
    for (method, path) in [
        ("PUT", "/minio/admin/v3/site-replication/add"),
        ("PUT", "/minio/admin/v3/site-replication/remove"),
        ("GET", "/minio/admin/v3/site-replication/info"),
        ("GET", "/minio/admin/v3/site-replication/metainfo"),
        ("GET", "/minio/admin/v3/site-replication/status"),
        ("PUT", "/minio/admin/v3/site-replication/edit"),
        ("PUT", "/minio/admin/v3/site-replication/peer/join"),
        ("PUT", "/minio/admin/v3/site-replication/peer/bucket-ops?bucket=b&operation=make-with-versioning"),
        ("PUT", "/minio/admin/v3/site-replication/peer/iam-item"),
        ("GET", "/minio/admin/v3/site-replication/peer/iam-revisions"),
        ("PUT", "/minio/admin/v3/site-replication/peer/bucket-meta"),
        ("GET", "/minio/admin/v3/site-replication/peer/idp-settings"),
        ("PUT", "/minio/admin/v3/site-replication/peer/edit"),
        ("PUT", "/minio/admin/v3/site-replication/peer/remove"),
        ("PUT", "/minio/admin/v3/site-replication/state/edit"),
        ("PUT", "/minio/admin/v3/site-replication/resync/op?operation=start"),
        ("POST", "/minio/admin/v3/site-replication/devnull"),
        ("POST", "/minio/admin/v3/site-replication/netperf"),
    ] {
        assert_eq!(status(state, method, path).await, 404, "{method} {path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn without_object_layer_the_reply_is_the_json_not_initialized_error() {
    let state = fresh();
    for (method, uri) in routes() {
        let response = send(admin_routes(state), method, &uri).await;
        assert_eq!(response.status().as_u16(), 503, "{method} {uri}");
        assert_eq!(response.headers().get("content-type").map(|value| value.to_str().unwrap()), Some("application/json"), "{uri}");
        assert!(response.headers().contains_key("x-amz-request-id"), "{uri}: standard headers");
        let body = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();
        assert!(String::from_utf8_lossy(&body).contains("Server not initialized"), "{uri}");
    }
}

/// API_ROOT call as the route table would hand it to a handler, with a body.
fn call(app: &'static AppState, body: &str) -> AdminCall {
    let req = http::Request::builder().method("PUT").uri(API_ROOT).body(Body::from(body.to_string())).unwrap();
    AdminCall::new(app, "Test", RestReq::new(req), (s3lite_ctx::Ctx::background(), Default::default()))
}

async fn failure<T>(result: Result<T, AdminErr>) -> (u16, String) {
    let AdminErr(response) = result.err().expect("an error reply");
    let status = response.status().as_u16();
    let body = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (status, String::from_utf8_lossy(&body).into_owned())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_body_that_is_not_the_expected_json_is_an_invalid_request() {
    for body in ["", "not json", "{\"name\":1}", "{}"] {
        let mut admin_call = call(fresh(), body);
        let (status, text) = failure(json_body::<Vec<admin_types::PeerSite>>(&mut admin_call).await).await;
        assert_eq!(status, 400, "{body:?}: {text}");
        assert!(text.contains("\"error\""), "{body:?}: {text}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_json_of_the_operator_calls_is_plain() {
    let mut admin_call = call(fresh(), r#"[{"name":"site1","endpoints":"http://a:9000","accessKey":"ak","secretKey":"sk"}]"#);
    let sites: Vec<admin_types::PeerSite> = json_body(&mut admin_call).await.ok().expect("plain JSON of the sites");
    assert_eq!((sites[0].name.as_str(), sites[0].endpoint.as_str(), sites[0].access_key.as_str()), ("site1", "http://a:9000", "ak"));
    let mut admin_call = call(fresh(), r#"{"requestingDepID":"","sites":null,"all":true}"#);
    let request: admin_types::SRRemoveReq = json_body(&mut admin_call).await.ok().expect("plain JSON of the remove request");
    assert!(request.remove_all && request.site_names.is_empty());
}

// ---- the gRPC service of the calls between the sites, mounted on the admin router ----

async fn grpc(app: &'static AppState, path: &str, headers: &[(&str, &str)]) -> axum::response::Response {
    let mut req = http::Request::builder().method("POST").uri(path).header("content-type", "application/grpc").header("te", "trailers");
    for (k, value) in headers {
        req = req.header(*k, *value);
    }
    // an empty message: the flag byte and a zero length
    admin_routes(app).oneshot(req.body(Body::from(vec![0u8; 5])).unwrap()).await.unwrap()
}

fn grpc_status(resp: &axum::response::Response) -> String {
    resp.headers().get("grpc-status").map(|header| header.to_str().unwrap().to_string()).unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_site_service_is_mounted_and_wants_a_token() {
    let state = fresh();
    for method in ["Info", "Join", "EditPeer", "RemovePeer", "EditState", "MetaInfo", "ReplicateIamItem", "IamRevisions", "BucketOp", "ReplicateBucketMeta", "IdpSettings", "NetPerf"] {
        let response = grpc(state, &format!("{}{method}", s3lite_sitepb::SERVICE_PREFIX), &[]).await;
        assert_eq!(response.status().as_u16(), 200, "{method}");
        assert_eq!(grpc_status(&response), "16", "{method}: unauthenticated");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_with_a_skewed_time_is_rejected_before_the_account_is_looked_up() {
    let old = (s3lite_sitepb::now_nanos() - 3_600_000_000_000).to_string();
    let path = format!("{}Info", s3lite_sitepb::SERVICE_PREFIX);
    let token = s3lite_sitepb::token("secret", &path, old.parse().unwrap());
    let response = grpc(fresh(), &path, &[("x-site-key", "key"), ("x-site-time", &old), ("x-site-token", &token)]).await;
    assert_eq!(grpc_status(&response), "16");
    // the message is percent-encoded in the header
    assert!(response.headers().get("grpc-message").is_some_and(|message| message.to_str().unwrap().contains("too%20far")));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_method_of_the_service_is_unimplemented() {
    let response = grpc(fresh(), &format!("{}Nope", s3lite_sitepb::SERVICE_PREFIX), &[]).await;
    assert_eq!(grpc_status(&response), "12");
}

#[test]
fn a_call_needs_the_admin_action_the_madmin_handler_checked() {
    use s3lite_api::pkg::policy;
    use s3lite_sitepb::Perm;
    assert!(action_of(Perm::ServerInfo) == policy::SERVER_INFO_ADMIN_ACTION);
    assert!(action_of(Perm::Add) == policy::SITE_REPLICATION_ADD_ACTION);
    assert!(action_of(Perm::Operation) == policy::SITE_REPLICATION_OPERATION_ACTION);
    assert!(action_of(Perm::Remove) == policy::SITE_REPLICATION_REMOVE_ACTION);
    assert!(action_of(Perm::Info) == policy::SITE_REPLICATION_INFO_ACTION);
}

#[test]
fn an_error_becomes_the_status_of_its_admin_api_class() {
    let error = err_sr_invalid_request(anyhow::anyhow!("nothing to remove"));
    let state = status_of(&error);
    assert_eq!(state.code(), tonic::Code::InvalidArgument);
    assert!(state.message().contains("nothing to remove"), "{}", state.message());
    assert_eq!(status_of(&anyhow::anyhow!("disk on fire")).code(), tonic::Code::Internal);
}
