//! The edges of the metrics endpoints: public endpoints that need no token, a scrape before the collectors exist, and the
//! list of the v3 metrics as JSON and as a table.
use super::server::TestServer;
use crate::cmd::{content_type, v3};
use crate::cmd::metrics_router::metrics_router_with;
use crate::cmd::metrics_v3_handler::{MetricDisplay, V3Answer, new_metrics_v3_server};
use s3lite_services::cmd::{AppState, PoolDecommissionControl, TierLookup, buckets, metrics};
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

async fn get(router: &axum::Router, path: &str, content_type: Option<&str>) -> (u16, String) {
    let mut request = http::Request::builder().uri(path);
    if let Some(content_type) = content_type {
        request = request.header("content-type", content_type);
    }
    let response = router.clone().oneshot(request.body(Body::empty()).unwrap()).await.unwrap();
    let (parts, body) = response.into_parts();
    (parts.status.as_u16(), String::from_utf8_lossy(&axum::body::to_bytes(body, 64 << 20).await.unwrap()).into_owned())
}

#[tokio::test(flavor = "multi_thread")]
async fn public_endpoints_are_scraped_without_a_token() {
    let server = TestServer::start("metrics-public").await;
    let router = metrics_router_with(server.app, false);
    for path in ["/minio/prometheus/metrics", "/minio/v2/metrics/cluster", "/minio/v2/metrics/bucket", "/minio/v2/metrics/node", "/minio/v2/metrics/resource", "/minio/metrics/v3/system/drive"] {
        let (status, body) = get(&router, path, None).await;
        assert_eq!(status, 200, "{path}: {body}");
    }
    let guarded = metrics_router_with(server.app, true);
    for path in ["/minio/prometheus/metrics", "/minio/metrics/v3/system/drive"] {
        assert_eq!(get(&guarded, path, None).await.0, 403, "{path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_scrape_before_the_collectors_exist_says_the_server_is_not_initialized() {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    let router = metrics_router_with(state, false);
    let (status, body) = get(&router, "/minio/v2/metrics/cluster", None).await;
    assert_eq!(status, 503, "{body}");
    assert!(body.contains("Server not initialized"), "{body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_v3_list_is_json_for_a_json_caller_and_a_table_for_the_others() {
    let server = TestServer::start("metrics-v3-list").await;
    let router = metrics_router_with(server.app, false);
    let (status, body) = get(&router, "/minio/metrics/v3/system/drive?list", Some("application/json")).await;
    assert_eq!(status, 200, "{body}");
    let metrics: serde_json::Value = serde_json::from_str(&body).expect("a JSON list");
    assert!(metrics.as_array().is_some_and(|list| !list.is_empty() && list[0]["name"].is_string()), "{body}");
    let (status, buckets) = get(&router, "/minio/metrics/v3/bucket/api/docs?list", Some("application/json")).await;
    assert_eq!(status, 200, "{buckets}");
    let (status, table) = get(&router, "/minio/metrics/v3/system/drive?list", None).await;
    assert_eq!(status, 200, "{table}");
    assert!(table.starts_with("| Name | Type | Help | Labels |\n| ---- | ---- | ---- | ------ |\n"), "{table}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_root_of_the_v3_metrics_names_no_group() {
    let server = TestServer::start("metrics-v3-root").await;
    let v3 = new_metrics_v3_server(server.app);
    assert!(matches!(v3.handle("/", false, Vec::new()), V3Answer::NotFound));
    assert!(matches!(v3.handle("/", true, Vec::new()), V3Answer::NotFound));
}

#[test]
fn a_metric_row_shows_its_labels_in_code_quotes() {
    let labeled = MetricDisplay { name: "a".to_string(), help: "help".to_string(), type_: "gauge".to_string(), labels: vec!["x".to_string(), "y".to_string()] };
    assert_eq!(labeled.table_row(), "| `a` | `gauge` | help | `x,y` |\n");
    let plain = MetricDisplay { labels: Vec::new(), ..labeled };
    assert_eq!(plain.table_row(), "| `a` | `gauge` | help |  |\n");
}
