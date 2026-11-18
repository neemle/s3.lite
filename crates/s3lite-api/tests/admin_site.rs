//! The operator calls of site replication (`/api/v1/site-replication`) as native handlers: their routes, the error they answer
//! without an object layer, the input they parse; and the gRPC service of the calls between the sites as the admin router
//! mounts it.
use axum::body::Body;
use s3lite_api::cmd::rest_kit::{AdminCall, AdminErr, RestReq};
use s3lite_api::cmd::api_v1::{action_of, status_of};
use s3lite_api::cmd::*;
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

const A: &str = "/api/v1/site-replication";

/// Every operator route with a request that matches it.
fn routes() -> Vec<(&'static str, String)> {
    let v = [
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
    v.into_iter().map(|(m, p)| (m, format!("{A}{p}"))).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_operator_route_is_served() {
    let st = fresh();
    for (m, uri) in routes() {
        let s = status(st, m, &uri).await;
        assert!(s != 404 && s != 405, "{m} {uri}: {s}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn other_methods_are_not_allowed() {
    let st = fresh();
    for (m, uri) in routes() {
        let other = if m == "PATCH" { "HEAD" } else { "PATCH" };
        assert_eq!(status(st, other, &uri).await, 405, "{other} {uri}");
    }
    assert_eq!(status(st, "GET", &format!("{A}/resync/start")).await, 405);
    assert_eq!(status(st, "GET", &format!("{A}/edit")).await, 405);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_peer_to_peer_madmin_routes_are_gone() {
    let st = fresh();
    for (m, path) in [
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
        assert_eq!(status(st, m, path).await, 404, "{m} {path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn without_object_layer_the_reply_is_the_json_not_initialized_error() {
    let st = fresh();
    for (m, uri) in routes() {
        let resp = send(admin_routes(st), m, &uri).await;
        assert_eq!(resp.status().as_u16(), 503, "{m} {uri}");
        assert_eq!(resp.headers().get("content-type").map(|v| v.to_str().unwrap()), Some("application/json"), "{uri}");
        assert!(resp.headers().contains_key("x-amz-request-id"), "{uri}: standard headers");
        let body = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
        assert!(String::from_utf8_lossy(&body).contains("Server not initialized"), "{uri}");
    }
}

/// A call as the route table would hand it to a handler, with a body.
fn call(app: &'static AppState, body: &str) -> AdminCall {
    let req = http::Request::builder().method("PUT").uri(A).body(Body::from(body.to_string())).unwrap();
    AdminCall::new(app, "Test", RestReq::new(req), (s3lite_ctx::Ctx::background(), Default::default()))
}

async fn failure<T>(r: Result<T, AdminErr>) -> (u16, String) {
    let AdminErr(resp) = r.err().expect("an error reply");
    let status = resp.status().as_u16();
    let body = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    (status, String::from_utf8_lossy(&body).into_owned())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_body_that_is_not_the_expected_json_is_an_invalid_request() {
    for body in ["", "not json", "{\"name\":1}", "{}"] {
        let mut c = call(fresh(), body);
        let (status, text) = failure(json_body::<Vec<admin_types::PeerSite>>(&mut c).await).await;
        assert_eq!(status, 400, "{body:?}: {text}");
        assert!(text.contains("\"error\""), "{body:?}: {text}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_json_of_the_operator_calls_is_plain() {
    let mut c = call(fresh(), r#"[{"name":"site1","endpoints":"http://a:9000","accessKey":"ak","secretKey":"sk"}]"#);
    let sites: Vec<admin_types::PeerSite> = json_body(&mut c).await.ok().expect("plain JSON of the sites");
    assert_eq!((sites[0].name.as_str(), sites[0].endpoint.as_str(), sites[0].access_key.as_str()), ("site1", "http://a:9000", "ak"));
    let mut c = call(fresh(), r#"{"requestingDepID":"","sites":null,"all":true}"#);
    let req: admin_types::SRRemoveReq = json_body(&mut c).await.ok().expect("plain JSON of the remove request");
    assert!(req.remove_all && req.site_names.is_empty());
}

// ---- the gRPC service of the calls between the sites, mounted on the admin router ----

async fn grpc(app: &'static AppState, path: &str, headers: &[(&str, &str)]) -> axum::response::Response {
    let mut req = http::Request::builder().method("POST").uri(path).header("content-type", "application/grpc").header("te", "trailers");
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    // an empty message: the flag byte and a zero length
    admin_routes(app).oneshot(req.body(Body::from(vec![0u8; 5])).unwrap()).await.unwrap()
}

fn grpc_status(resp: &axum::response::Response) -> String {
    resp.headers().get("grpc-status").map(|v| v.to_str().unwrap().to_string()).unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_site_service_is_mounted_and_wants_a_token() {
    let st = fresh();
    for method in ["Info", "Join", "EditPeer", "RemovePeer", "EditState", "MetaInfo", "ReplicateIamItem", "IamRevisions", "BucketOp", "ReplicateBucketMeta", "IdpSettings", "NetPerf"] {
        let resp = grpc(st, &format!("{}{method}", s3lite_sitepb::SERVICE_PREFIX), &[]).await;
        assert_eq!(resp.status().as_u16(), 200, "{method}");
        assert_eq!(grpc_status(&resp), "16", "{method}: unauthenticated");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_with_a_skewed_time_is_rejected_before_the_account_is_looked_up() {
    let old = (s3lite_sitepb::now_nanos() - 3_600_000_000_000).to_string();
    let path = format!("{}Info", s3lite_sitepb::SERVICE_PREFIX);
    let token = s3lite_sitepb::token("secret", &path, old.parse().unwrap());
    let resp = grpc(fresh(), &path, &[("x-site-key", "key"), ("x-site-time", &old), ("x-site-token", &token)]).await;
    assert_eq!(grpc_status(&resp), "16");
    // the message is percent-encoded in the header
    assert!(resp.headers().get("grpc-message").is_some_and(|m| m.to_str().unwrap().contains("too%20far")));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_method_of_the_service_is_unimplemented() {
    let resp = grpc(fresh(), &format!("{}Nope", s3lite_sitepb::SERVICE_PREFIX), &[]).await;
    assert_eq!(grpc_status(&resp), "12");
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
    let err = err_sr_invalid_request(anyhow::anyhow!("nothing to remove"));
    let st = status_of(&err);
    assert_eq!(st.code(), tonic::Code::InvalidArgument);
    assert!(st.message().contains("nothing to remove"), "{}", st.message());
    assert_eq!(status_of(&anyhow::anyhow!("disk on fire")).code(), tonic::Code::Internal);
}
