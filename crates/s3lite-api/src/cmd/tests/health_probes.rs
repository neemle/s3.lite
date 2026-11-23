//! The health endpoints of a node: liveness, readiness and the two cluster probes, GET and HEAD, on a node that is up, on a
//! node that is not initialized, and on a node that lost its drives.
use super::server::TestServer;
use axum::http::header;
use crate::cmd::cluster;
use crate::cmd::healthcheck_handler::UNAVAILABLE;
use crate::cmd::healthcheck_router::{HEALTH_CHECK_CLUSTER_PATH, HEALTH_CHECK_CLUSTER_READ_PATH, health_check_router};
use crate::cmd::peer_rest_server::reply;
use s3lite_config::internal::config::drive;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_services::cmd::{
    AppState, AuthPorts, HEALTH_CHECK_LIVENESS_PATH, HEALTH_CHECK_READINESS_PATH,
    PoolDecommissionControl, SrDepsPorts, TierLookup, iam,
};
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
use crate::internal::http as xhttp;
use axum::body::Body;
use std::time::Duration;
use tower::ServiceExt;

struct Probe {
    status: u16,
    headers: http::HeaderMap,
}

impl Probe {
    fn header(&self, name: &str) -> &str {
        self.headers.get(name).and_then(|value| value.to_str().ok()).unwrap_or_default()
    }
}

async fn probe(app: &'static AppState, method: &str, path: &str) -> Probe {
    let request = http::Request::builder().method(method).uri(format!("{HEALTH_CHECK_PATH_PREFIX}{path}")).body(Body::empty()).unwrap();
    let response = health_check_router(app).oneshot(request).await.unwrap();
    Probe { status: response.status().as_u16(), headers: response.headers().clone() }
}

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_that_is_up_answers_every_probe_with_200() {
    let server = TestServer::start("health-up").await;
    for path in [HEALTH_CHECK_LIVENESS_PATH, HEALTH_CHECK_READINESS_PATH, HEALTH_CHECK_CLUSTER_PATH, HEALTH_CHECK_CLUSTER_READ_PATH] {
        for method in ["GET", "HEAD"] {
            assert_eq!(probe(server.app, method, path).await.status, 200, "{method} {path}");
        }
    }
    let cluster = probe(server.app, "GET", HEALTH_CHECK_CLUSTER_PATH).await;
    assert_eq!(cluster.header(xhttp::SRV_WRITE_QUORUM), "3");
    assert_eq!(cluster.header(xhttp::SRV_STORAGE_CLASS_DEFAULTS), "false", "the storage class config of a booted node is initialized");
    let read = probe(server.app, "GET", HEALTH_CHECK_CLUSTER_READ_PATH).await;
    assert_eq!(read.header(xhttp::SRV_READ_QUORUM), "2");
    let maintenance = probe(server.app, "GET", &format!("{HEALTH_CHECK_CLUSTER_PATH}?maintenance=true")).await;
    assert_eq!(maintenance.status, 412, "a maintenance check does not count the drives of the node it asks, so a single node cannot be taken down");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_probe_of_a_peer_is_answered_without_looking_at_the_node() {
    let app = fresh();
    for path in [HEALTH_CHECK_LIVENESS_PATH, HEALTH_CHECK_READINESS_PATH] {
        let request = http::Request::builder().uri(format!("{HEALTH_CHECK_PATH_PREFIX}{path}")).header(xhttp::SRV_PEER_CALL, "true").body(Body::empty()).unwrap();
        let response = health_check_router(app).oneshot(request).await.unwrap();
        assert_eq!(response.status(), 200, "{path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_that_is_not_initialized_says_what_it_misses() {
    let app = fresh();
    for path in [HEALTH_CHECK_CLUSTER_PATH, HEALTH_CHECK_CLUSTER_READ_PATH] {
        let reply = probe(app, "GET", path).await;
        assert_eq!((reply.status, reply.header(xhttp::SRV_SERVER_STATUS)), (503, UNAVAILABLE), "{path}");
    }
    for path in [HEALTH_CHECK_LIVENESS_PATH, HEALTH_CHECK_READINESS_PATH] {
        let reply = probe(app, "GET", path).await;
        assert_eq!((reply.status, reply.header(xhttp::SRV_SERVER_STATUS)), (200, UNAVAILABLE), "{path} answers but flags the node offline");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cluster_probe_names_the_service_that_is_not_ready() {
    let server = TestServer::start("health-parts").await;
    let state = server.app;
    let metadata = state.buckets.bucket_metadata_sys.write().take();
    assert_eq!(probe(state, "GET", HEALTH_CHECK_CLUSTER_PATH).await.header(xhttp::SRV_SERVER_STATUS), "bucket-metadata-offline");
    *state.buckets.bucket_metadata_sys.write() = metadata;
    let iam = state.iam.iam_sys.write().take();
    assert_eq!(probe(state, "GET", HEALTH_CHECK_CLUSTER_PATH).await.header(xhttp::SRV_SERVER_STATUS), "iam-offline");
    *state.iam.iam_sys.write() = iam;
    assert_eq!(probe(state, "GET", HEALTH_CHECK_CLUSTER_PATH).await.status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_that_lost_its_drives_fails_the_probes_and_a_maintenance_check_says_412() {
    let server = TestServer::start("health-lost").await;
    let drives: Vec<String> = server.app.infra.drives.snapshot().into_iter().flatten().map(|drive| drive.endpoint().path.clone()).collect();
    for drive in drives.iter().take(3) {
        std::fs::remove_dir_all(drive).unwrap();
    }
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let cluster = probe(server.app, "GET", HEALTH_CHECK_CLUSTER_PATH).await;
    assert_eq!(cluster.status, 503);
    assert_eq!(probe(server.app, "GET", &format!("{HEALTH_CHECK_CLUSTER_PATH}?maintenance=true")).await.status, 412);
    assert_eq!(probe(server.app, "GET", HEALTH_CHECK_CLUSTER_READ_PATH).await.status, 503);
    assert_eq!(probe(server.app, "GET", &format!("{HEALTH_CHECK_CLUSTER_READ_PATH}?maintenance=true")).await.status, 412);
}
