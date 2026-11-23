//! The bucket quota, replication and bucket metadata calls of the admin REST API under `/api/v1`
//! (`/buckets/{bucket}/quota`, `/replication-targets`, `/replication/diff`, `/replication/mrf`, `/bucket-metadata`): every
//! route answers by method and query pattern, a server without object layer answers in the JSON error format, the admin_types
//! paths are gone, and the helpers behind the handlers (target updates, absent configs, query values, stream lines).
use axum::body::Body;
use s3lite_api::cmd::rest_kit::{AdminCall, AdminErr, Frame, RestReq};
use anyhow::anyhow;
use s3lite_api::cmd::{
    AdminAPIHandlers, ExportedConfig, ImportMetaReport, apply_target_update, json_lines, or_absent,
    query_values,
};
use s3lite_api::cmd::api_v1::admin_routes;
use s3lite_config::internal::config;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_services::cmd::{
    AppState, BUCKET_LIFECYCLE_CONFIG, BUCKET_POLICY_CONFIG, BUCKET_QUOTA_CONFIG_FILE,
    BUCKET_TARGETS_FILE, BUCKET_VERSIONING_CONFIG, OBJECT_LOCK_CONFIG, PoolDecommissionControl,
    TierLookup, api,
};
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

const API_ROOT: &str = "/api/v1";

/// Every route: method and a request that matches it.
const ROUTES: &[(&str, &str)] = &[
    ("GET", "/buckets/photos/quota"),
    ("PUT", "/buckets/photos/quota"),
    ("GET", "/buckets/photos/replication-targets"),
    ("GET", "/buckets/photos/replication-targets?type=replication"),
    ("PUT", "/buckets/photos/replication-targets"),
    ("PUT", "/buckets/photos/replication-targets?update=true&creds=true"),
    ("DELETE", "/buckets/photos/replication-targets?arn=arn:minio:replication::id:photos"),
    ("POST", "/buckets/photos/replication/diff"),
    ("POST", "/buckets/photos/replication/diff?arn=a&prefix=p&verbose=true"),
    ("GET", "/buckets/photos/replication/mrf"),
    ("GET", "/buckets/photos/replication/mrf?node=n1"),
    ("GET", "/bucket-metadata"),
    ("GET", "/bucket-metadata?bucket=photos"),
    ("PUT", "/bucket-metadata"),
];

/// Paths of the admin_types protocol that this API does not serve any more.
const OLD_PATHS: &[(&str, &str)] = &[
    ("GET", "/minio/admin/v3/get-bucket-quota?bucket=photos"),
    ("PUT", "/minio/admin/v3/set-bucket-quota?bucket=photos"),
    ("GET", "/minio/admin/v3/list-remote-targets?bucket=photos&type=replication"),
    ("PUT", "/minio/admin/v3/set-remote-target?bucket=photos"),
    ("DELETE", "/minio/admin/v3/remove-remote-target?bucket=photos&arn=a"),
    ("POST", "/minio/admin/v3/replication/diff?bucket=photos"),
    ("GET", "/minio/admin/v3/replication/mrf?bucket=photos"),
    ("GET", "/minio/admin/v3/export-bucket-metadata"),
    ("PUT", "/minio/admin/v3/import-bucket-metadata"),
];

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

async fn send(app: &'static AppState, method: &str, uri: &str) -> axum::response::Response {
    let req = http::Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
    admin_routes(app).oneshot(req).await.unwrap()
}

async fn status(method: &str, uri: &str) -> u16 {
    send(fresh(), method, uri).await.status().as_u16()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_route_is_served() {
    for (method, path) in ROUTES {
        let status = status(method, &format!("{API_ROOT}{path}")).await;
        assert!(status != 404 && status != 405, "{method} {path}: {status}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn other_methods_get_405() {
    for (_, path) in ROUTES {
        assert_eq!(status("PATCH", &format!("{API_ROOT}{path}")).await, 405, "PATCH {path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_method_that_the_path_does_not_have_gets_405() {
    for (method, path) in [
        ("DELETE", "/buckets/photos/quota"),
        ("POST", "/buckets/photos/replication-targets"),
        ("GET", "/buckets/photos/replication/diff"),
        ("POST", "/buckets/photos/replication/mrf"),
        ("DELETE", "/bucket-metadata"),
    ] {
        assert_eq!(status(method, &format!("{API_ROOT}{path}")).await, 405, "{method} {path}");
    }
}

/// The removal of a remote target names the target in the query: without it there is no route for the call.
#[tokio::test(flavor = "multi_thread")]
async fn removing_a_target_needs_its_arn() {
    let status = status("DELETE", &format!("{API_ROOT}/buckets/photos/replication-targets")).await;
    assert!(status == 404 || status == 405, "without arn: {status}");
    assert!(self::status("DELETE", &format!("{API_ROOT}/buckets/photos/replication-targets?arn=a")).await != 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_madmin_paths_are_gone() {
    for (method, uri) in OLD_PATHS {
        assert_eq!(status(method, uri).await, 404, "{method} {uri}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn without_an_object_layer_the_reply_is_the_json_error() {
    for (method, path) in ROUTES {
        let response = send(fresh(), method, &format!("{API_ROOT}{path}")).await;
        assert_eq!(response.status().as_u16(), 503, "{method} {path}");
        assert_eq!(response.headers().get("content-type").and_then(|value| value.to_str().ok()), Some("application/json"), "{method} {path}");
        assert!(response.headers().contains_key("x-amz-request-id"), "{method} {path}: standard headers");
        let body = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap_or_else(|error| panic!("{method} {path}: {error}"));
        assert!(json["error"].as_str().is_some_and(|error_text| error_text.contains("Server not initialized")), "{method} {path}: {json}");
    }
}

/// API_ROOT call as the route table would hand it to a handler.
fn call(app: &'static AppState, method: &str, uri: &str, vars: &[(&str, &str)]) -> AdminCall {
    let req = http::Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
    AdminCall::new(app, "Test", RestReq::new(req), (s3lite_ctx::Ctx::background(), vars.iter().map(|(k, admin_call)| (k.to_string(), admin_call.to_string())).collect()))
}

/// The status and the JSON body of the error reply of a failed call.
async fn failure<T>(result: Result<T, AdminErr>) -> (u16, serde_json::Value) {
    let AdminErr(response) = result.err().expect("the call ends with an error reply");
    let status = response.status().as_u16();
    let body = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&body).expect("a JSON error body"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_handler_called_without_an_object_layer_ends_with_the_json_error() {
    let app = fresh();
    let api = AdminAPIHandlers::of(app);
    let vars = [("bucket", "photos")];
    let (status, body) = failure(api.get_bucket_quota_config_handler(call(app, "GET", "/api/v1/buckets/photos/quota", &vars)).await).await;
    assert_eq!(status, 503);
    assert!(body["error"].is_string(), "{body}");
    let (status, _) = failure(api.replication_mrf_handler(call(app, "GET", "/api/v1/buckets/photos/replication/mrf?node=n1", &vars)).await).await;
    assert_eq!(status, 503);
    let (status, _) = failure(api.import_bucket_metadata_handler(call(app, "PUT", "/api/v1/bucket-metadata", &[])).await).await;
    assert_eq!(status, 503);
}

fn target() -> admin_types::BucketTarget {
    admin_types::BucketTarget { endpoint: "remote:9000".into(), target_bucket: "dst".into(), secure: true, path: "auto".into(), bandwidth_limit: 7, replication_sync: true, disable_proxy: true, ..Default::default() }
}

fn stored() -> admin_types::BucketTarget {
    admin_types::BucketTarget { endpoint: "old:9000".into(), target_bucket: "old".into(), path: "off".into(), arn: "arn:1".into(), ..Default::default() }
}

#[test]
fn an_update_overlays_only_the_named_operation() {
    let cases: [(admin_types::TargetUpdateType, fn(&admin_types::BucketTarget) -> bool); 5] = [
        (admin_types::SYNC_UPDATE_TYPE, |bucket_target| bucket_target.replication_sync && bucket_target.endpoint == "old:9000" && bucket_target.path == "off"),
        (admin_types::PROXY_UPDATE_TYPE, |bucket_target| bucket_target.disable_proxy && !bucket_target.replication_sync),
        (admin_types::PATH_UPDATE_TYPE, |bucket_target| bucket_target.path == "auto" && bucket_target.endpoint == "old:9000"),
        (admin_types::BANDWIDTH_LIMIT_UPDATE_TYPE, |bucket_target| bucket_target.bandwidth_limit == 7 && bucket_target.path == "off"),
        (admin_types::CREDENTIALS_UPDATE_TYPE, |bucket_target| bucket_target.endpoint == "remote:9000" && bucket_target.target_bucket == "dst" && bucket_target.secure && bucket_target.path == "off"),
    ];
    for (op, expected) in cases {
        let mut tgt = stored();
        apply_target_update(&mut tgt, &target(), op, false);
        assert!(expected(&tgt), "{op}: {} {} {}", tgt.endpoint, tgt.path, tgt.bandwidth_limit);
        assert_eq!(tgt.arn, "arn:1", "{op}: the ARN stays");
    }
}

#[test]
fn site_replication_credentials_are_never_updated() {
    let mut tgt = stored();
    apply_target_update(&mut tgt, &target(), admin_types::CREDENTIALS_UPDATE_TYPE, true);
    assert_eq!((tgt.endpoint.as_str(), tgt.target_bucket.as_str(), tgt.secure), ("old:9000", "old", false));
}

#[test]
fn an_unknown_operation_changes_nothing() {
    let mut tgt = stored();
    apply_target_update(&mut tgt, &target(), admin_types::CONFIGURATION_UPDATE_TYPE, false);
    assert_eq!(tgt.endpoint, "old:9000");
    assert_eq!(tgt.path, "off");
}

#[test]
fn the_update_operations_are_the_true_query_keys() {
    let admin_call = call(fresh(), "PUT", "/api/v1/buckets/b/replication-targets?update=true&creds=true&path=true&sync=false&bogus=true", &[]);
    assert_eq!(admin_types::get_target_update_ops(&query_values(&admin_call)), vec![admin_types::CREDENTIALS_UPDATE_TYPE, admin_types::PATH_UPDATE_TYPE]);
    let none = call(fresh(), "PUT", "/api/v1/buckets/b/replication-targets", &[]);
    assert!(admin_types::get_target_update_ops(&query_values(&none)).is_empty());
}

#[test]
fn a_missing_config_is_absent_and_other_errors_stay() {
    let absent = |error: &anyhow::Error| error.to_string() == "gone";
    assert_eq!(or_absent(Ok(5), absent).unwrap(), Some(5));
    assert_eq!(or_absent::<i32>(Err(anyhow::anyhow!("gone")), absent).unwrap(), None);
    assert_eq!(or_absent::<i32>(Err(anyhow::anyhow!("disk")), absent).unwrap_err().to_string(), "disk");
}

#[test]
fn the_streams_write_lines_and_a_space_when_idle() {
    let line = json_lines(Frame::Item(serde_json::json!({"bucket": "photos"}))).unwrap();
    assert_eq!(line.as_ref(), b"{\"bucket\":\"photos\"}\n");
    assert_eq!(json_lines::<u8>(Frame::Idle).unwrap().as_ref(), b" ");
}

#[test]
fn the_archive_holds_the_config_files_the_import_reads() {
    let files: Vec<&str> = ExportedConfig::ALL.iter().map(|config| config.file()).collect();
    assert_eq!(files.len(), 11);
    for f in [BUCKET_POLICY_CONFIG, BUCKET_LIFECYCLE_CONFIG, BUCKET_QUOTA_CONFIG_FILE, OBJECT_LOCK_CONFIG, BUCKET_VERSIONING_CONFIG, BUCKET_TARGETS_FILE] {
        assert!(files.contains(&f), "{f}");
    }
}

#[test]
fn the_import_report_names_the_status_of_each_config() {
    let mut rpt = ImportMetaReport::default();
    rpt.set_status("photos", BUCKET_QUOTA_CONFIG_FILE, None);
    rpt.set_status("photos", BUCKET_POLICY_CONFIG, Some(&anyhow::anyhow!("bad")));
    rpt.set_status("odd", "", Some(&anyhow::anyhow!("malformed")));
    let photos = &rpt.buckets["photos"];
    assert!(photos.quota.is_set && photos.quota.err.is_empty());
    assert!(photos.policy.is_set && photos.policy.err == "bad");
    assert_eq!(rpt.buckets["odd"].err, "malformed");
}
