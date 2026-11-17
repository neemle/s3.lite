//! The bucket quota, replication and bucket metadata calls of the admin REST API under `/api/v1`
//! (`/buckets/{bucket}/quota`, `/replication-targets`, `/replication/diff`, `/replication/mrf`, `/bucket-metadata`): every
//! route answers by method and query pattern, a server without object layer answers in the JSON error format, the madmin
//! paths are gone, and the helpers behind the handlers (target updates, absent configs, query values, stream lines).
use axum::body::Body;
use s3lite_api::cmd::rest_kit::{AdminCall, AdminErr, Frame, RestReq};
use s3lite_api::cmd::*;
use s3lite_api::madmin;
use tower::ServiceExt;

const A: &str = "/api/v1";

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

/// Paths of the madmin protocol that this API does not serve any more.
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
    adminRoutes(app, true).oneshot(req).await.unwrap()
}

async fn status(method: &str, uri: &str) -> u16 {
    send(fresh(), method, uri).await.status().as_u16()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_route_is_served() {
    for (method, path) in ROUTES {
        let status = status(method, &format!("{A}{path}")).await;
        assert!(status != 404 && status != 405, "{method} {path}: {status}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn other_methods_get_405() {
    for (_, path) in ROUTES {
        assert_eq!(status("PATCH", &format!("{A}{path}")).await, 405, "PATCH {path}");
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
        assert_eq!(status(method, &format!("{A}{path}")).await, 405, "{method} {path}");
    }
}

/// The removal of a remote target names the target in the query: without it there is no route for the call.
#[tokio::test(flavor = "multi_thread")]
async fn removing_a_target_needs_its_arn() {
    let status = status("DELETE", &format!("{A}/buckets/photos/replication-targets")).await;
    assert!(status == 404 || status == 405, "without arn: {status}");
    assert!(self::status("DELETE", &format!("{A}/buckets/photos/replication-targets?arn=a")).await != 404);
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
        let resp = send(fresh(), method, &format!("{A}{path}")).await;
        assert_eq!(resp.status().as_u16(), 503, "{method} {path}");
        assert_eq!(resp.headers().get("content-type").and_then(|v| v.to_str().ok()), Some("application/json"), "{method} {path}");
        assert!(resp.headers().contains_key("x-amz-request-id"), "{method} {path}: standard headers");
        let body = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap_or_else(|err| panic!("{method} {path}: {err}"));
        assert!(json["error"].as_str().is_some_and(|e| e.contains("Server not initialized")), "{method} {path}: {json}");
    }
}

/// A call as the route table would hand it to a handler.
fn call(app: &'static AppState, method: &str, uri: &str, vars: &[(&str, &str)]) -> AdminCall {
    let req = http::Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
    AdminCall { app, api: "Test", r: RestReq::new(req), ctx: s3lite_ctx::Ctx::background(), vars: vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() }
}

/// The status and the JSON body of the error reply of a failed call.
async fn failure<T>(r: Result<T, AdminErr>) -> (u16, serde_json::Value) {
    let AdminErr(resp) = r.err().expect("the call ends with an error reply");
    let status = resp.status().as_u16();
    let body = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&body).expect("a JSON error body"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_handler_called_without_an_object_layer_ends_with_the_json_error() {
    let app = fresh();
    let api = adminAPIHandlers { app };
    let vars = [("bucket", "photos")];
    let (status, body) = failure(api.GetBucketQuotaConfigHandler(call(app, "GET", "/api/v1/buckets/photos/quota", &vars)).await).await;
    assert_eq!(status, 503);
    assert!(body["error"].is_string(), "{body}");
    let (status, _) = failure(api.ReplicationMRFHandler(call(app, "GET", "/api/v1/buckets/photos/replication/mrf?node=n1", &vars)).await).await;
    assert_eq!(status, 503);
    let (status, _) = failure(api.ImportBucketMetadataHandler(call(app, "PUT", "/api/v1/bucket-metadata", &[])).await).await;
    assert_eq!(status, 503);
}

fn target() -> madmin::BucketTarget {
    madmin::BucketTarget { Endpoint: "remote:9000".into(), TargetBucket: "dst".into(), Secure: true, Path: "auto".into(), BandwidthLimit: 7, ReplicationSync: true, DisableProxy: true, ..Default::default() }
}

fn stored() -> madmin::BucketTarget {
    madmin::BucketTarget { Endpoint: "old:9000".into(), TargetBucket: "old".into(), Path: "off".into(), Arn: "arn:1".into(), ..Default::default() }
}

#[test]
fn an_update_overlays_only_the_named_operation() {
    let cases: [(madmin::TargetUpdateType, fn(&madmin::BucketTarget) -> bool); 5] = [
        (madmin::SyncUpdateType, |t| t.ReplicationSync && t.Endpoint == "old:9000" && t.Path == "off"),
        (madmin::ProxyUpdateType, |t| t.DisableProxy && !t.ReplicationSync),
        (madmin::PathUpdateType, |t| t.Path == "auto" && t.Endpoint == "old:9000"),
        (madmin::BandwidthLimitUpdateType, |t| t.BandwidthLimit == 7 && t.Path == "off"),
        (madmin::CredentialsUpdateType, |t| t.Endpoint == "remote:9000" && t.TargetBucket == "dst" && t.Secure && t.Path == "off"),
    ];
    for (op, expected) in cases {
        let mut tgt = stored();
        applyTargetUpdate(&mut tgt, &target(), op, false);
        assert!(expected(&tgt), "{op}: {} {} {}", tgt.Endpoint, tgt.Path, tgt.BandwidthLimit);
        assert_eq!(tgt.Arn, "arn:1", "{op}: the ARN stays");
    }
}

#[test]
fn site_replication_credentials_are_never_updated() {
    let mut tgt = stored();
    applyTargetUpdate(&mut tgt, &target(), madmin::CredentialsUpdateType, true);
    assert_eq!((tgt.Endpoint.as_str(), tgt.TargetBucket.as_str(), tgt.Secure), ("old:9000", "old", false));
}

#[test]
fn an_unknown_operation_changes_nothing() {
    let mut tgt = stored();
    applyTargetUpdate(&mut tgt, &target(), madmin::ConfigurationUpdateType, false);
    assert_eq!(tgt.Endpoint, "old:9000");
    assert_eq!(tgt.Path, "off");
}

#[test]
fn the_update_operations_are_the_true_query_keys() {
    let c = call(fresh(), "PUT", "/api/v1/buckets/b/replication-targets?update=true&creds=true&path=true&sync=false&bogus=true", &[]);
    assert_eq!(madmin::GetTargetUpdateOps(&queryValues(&c)), vec![madmin::CredentialsUpdateType, madmin::PathUpdateType]);
    let none = call(fresh(), "PUT", "/api/v1/buckets/b/replication-targets", &[]);
    assert!(madmin::GetTargetUpdateOps(&queryValues(&none)).is_empty());
}

#[test]
fn a_missing_config_is_absent_and_other_errors_stay() {
    let absent = |e: &anyhow::Error| e.to_string() == "gone";
    assert_eq!(orAbsent(Ok(5), absent).unwrap(), Some(5));
    assert_eq!(orAbsent::<i32>(Err(anyhow::anyhow!("gone")), absent).unwrap(), None);
    assert_eq!(orAbsent::<i32>(Err(anyhow::anyhow!("disk")), absent).unwrap_err().to_string(), "disk");
}

#[test]
fn the_streams_write_lines_and_a_space_when_idle() {
    let line = jsonLines(Frame::Item(serde_json::json!({"bucket": "photos"}))).unwrap();
    assert_eq!(line.as_ref(), b"{\"bucket\":\"photos\"}\n");
    assert_eq!(jsonLines::<u8>(Frame::Idle).unwrap().as_ref(), b" ");
}

#[test]
fn the_archive_holds_the_config_files_the_import_reads() {
    assert_eq!(exportedConfigFiles.len(), 11);
    for f in [bucketPolicyConfig, bucketLifecycleConfig, bucketQuotaConfigFile, objectLockConfig, bucketVersioningConfig, bucketTargetsFile] {
        assert!(exportedConfigFiles.contains(&f), "{f}");
    }
}

#[test]
fn the_import_report_names_the_status_of_each_config() {
    let mut rpt = importMetaReport::default();
    rpt.SetStatus("photos", bucketQuotaConfigFile, None);
    rpt.SetStatus("photos", bucketPolicyConfig, Some(&anyhow::anyhow!("bad")));
    rpt.SetStatus("odd", "", Some(&anyhow::anyhow!("malformed")));
    let photos = &rpt.Buckets["photos"];
    assert!(photos.Quota.IsSet && photos.Quota.Err.is_empty());
    assert!(photos.Policy.IsSet && photos.Policy.Err == "bad");
    assert_eq!(rpt.Buckets["odd"].Err, "malformed");
}
