//! The edges of the health probes: a node that is over its request capacity, a node with a healing drive, and a KMS or an
//! etcd that does not answer the readiness probe.
use super::admin_support::mark_healing;
use super::server::TestServer;
use anyhow::anyhow;
use async_trait::async_trait;
use axum::routing::get;
use crate::cmd::healthcheck_router::{HEALTH_CHECK_CLUSTER_PATH, health_check_router};
use s3lite_config::internal::config::drive;
use s3lite_crypto::internal::crypto::Type;
use s3lite_metacache::cmd::metacache_set::lock;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_services::cmd::{
    AppState, AuthPorts, ConfigStoreAccess, HEALTH_CHECK_LIVENESS_PATH,
    HEALTH_CHECK_READINESS_PATH, KmsAccess, PoolDecommissionControl, TierLookup,
};
use s3lite_types::cmd::HTTPRangeSpecMethods;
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
use crate::internal::kms;
use axum::body::Body;
use s3lite_etcd::{EtcdClient, KvBackend, RawWatch};
use std::collections::HashMap;
use std::sync::Arc;
use tower::ServiceExt;

struct Answer {
    status: u16,
    body: String,
    headers: http::HeaderMap,
}

async fn probe(app: &'static AppState, method: &str, path: &str) -> Answer {
    let request = http::Request::builder().method(method).uri(format!("{HEALTH_CHECK_PATH_PREFIX}{path}")).body(Body::empty()).unwrap();
    let response = health_check_router(app).oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    Answer { status: parts.status.as_u16(), body: String::from_utf8_lossy(&axum::body::to_bytes(body, 1 << 20).await.unwrap()).into_owned(), headers: parts.headers }
}

/// An etcd that answers or does not.
struct Etcd {
    answers: bool,
}

#[async_trait::async_trait]
impl KvBackend for Etcd {
    fn endpoints(&self) -> Vec<String> {
        vec!["etcd.test:2379".to_string()]
    }

    async fn range(&self, _key: Vec<u8>, _prefix: bool, _keys_only: bool) -> anyhow::Result<Vec<(Vec<u8>, Vec<u8>)>> {
        if self.answers { Ok(Vec::new()) } else { Err(anyhow::anyhow!("etcdserver: no leader")) }
    }

    async fn put(&self, _key: Vec<u8>, _value: Vec<u8>, _lease: i64) -> anyhow::Result<()> {
        Ok(())
    }

    async fn delete(&self, _key: Vec<u8>, _prefix: bool) -> anyhow::Result<()> {
        Ok(())
    }

    async fn grant(&self, _ttl: i64) -> anyhow::Result<i64> {
        Ok(1)
    }

    async fn revoke(&self, _lease: i64) -> anyhow::Result<()> {
        Ok(())
    }

    async fn keep_alive(&self, _lease: i64) -> anyhow::Result<()> {
        Ok(())
    }

    async fn watch(&self, _prefix: Vec<u8>) -> anyhow::Result<Box<dyn RawWatch>> {
        Err(anyhow::anyhow!("no watch"))
    }

    async fn lock(&self, _name: Vec<u8>, _lease: i64) -> anyhow::Result<()> {
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_over_its_request_capacity_is_busy_for_the_liveness_and_the_readiness_probe() {
    let server = TestServer::start("health-busy").await;
    server.app.tele.http_stats.add_requests_in_queue(1);
    for path in [HEALTH_CHECK_LIVENESS_PATH, HEALTH_CHECK_READINESS_PATH] {
        let head = probe(server.app, "HEAD", path).await;
        assert_eq!((head.status, head.body.as_str()), (503, ""), "{path}: a HEAD carries the status only");
        let get = probe(server.app, "GET", path).await;
        assert_eq!(get.status, 503, "{path}");
        assert_eq!(get.body, r#"{"error":"The service is unavailable. Please retry."}"#, "{path}");
    }
    server.app.tele.http_stats.add_requests_in_queue(-1);
    assert_eq!(probe(server.app, "GET", HEALTH_CHECK_READINESS_PATH).await.status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_with_a_healing_drive_says_how_many_in_a_maintenance_check() {
    let server = TestServer::start("health-healing").await;
    mark_healing(&server, 0).await;
    // The check of a maintenance leaves out the drives of the node it asks (it is about taking the node down).
    let others: HashMap<String, Arc<dyn StorageAPI>> = server.app.infra.drives.snapshot().into_iter().flatten().skip(1).map(|drive| (drive.endpoint().string(), drive)).collect();
    server.app.infra.drives.replace_map(others);
    let healing = probe(server.app, "GET", &format!("{HEALTH_CHECK_CLUSTER_PATH}?maintenance=true")).await;
    assert_eq!(healing.headers.get(xhttp::SRV_HEALING_DRIVES).and_then(|value| value.to_str().ok()), Some("1"), "{}", healing.status);
    assert!(probe(server.app, "GET", HEALTH_CHECK_CLUSTER_PATH).await.headers.get(xhttp::SRV_HEALING_DRIVES).is_none(), "only a maintenance check counts the healing drives");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kms_that_cannot_make_a_key_fails_the_readiness_probe() {
    let server = TestServer::start("health-kms").await;
    *server.app.cells.cfg.kms.write() = Some(Arc::new(*kms::new_builtin("default-key", &[7u8; 32]).expect("the built-in KMS")));
    assert_eq!(probe(server.app, "GET", HEALTH_CHECK_READINESS_PATH).await.status, 200, "a KMS that makes keys is ready");
    let mut broken = kms::new_builtin("default-key", &[7u8; 32]).expect("the built-in KMS");
    broken.default_key = "a-key-it-does-not-have".to_string();
    *server.app.cells.cfg.kms.write() = Some(Arc::new(*broken));
    let get = probe(server.app, "GET", HEALTH_CHECK_READINESS_PATH).await;
    assert_eq!((get.status, get.body.as_str()), (404, r#"{"error":"key with given key ID does not exist"}"#));
    let head = probe(server.app, "HEAD", HEALTH_CHECK_READINESS_PATH).await;
    assert_eq!((head.status, head.body.as_str()), (404, ""));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_etcd_that_does_not_answer_fails_the_readiness_probe() {
    let server = TestServer::start("health-etcd").await;
    *server.app.cells.cfg.etcd_client.write() = Some(Arc::new(EtcdClient::with_backend(Arc::new(Etcd { answers: true }), "/test/")));
    assert_eq!(probe(server.app, "GET", HEALTH_CHECK_READINESS_PATH).await.status, 200, "an etcd that answers is ready");
    *server.app.cells.cfg.etcd_client.write() = Some(Arc::new(EtcdClient::with_backend(Arc::new(Etcd { answers: false }), "/test/")));
    let get = probe(server.app, "GET", HEALTH_CHECK_READINESS_PATH).await;
    assert_eq!(get.status / 100, 5, "{}", get.body);
    assert!(get.body.contains("no leader"), "{}", get.body);
}
