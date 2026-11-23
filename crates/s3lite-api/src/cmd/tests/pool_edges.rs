//! The edges of the pool calls: a server whose arguments are not served, calls that another node answers, the operations that
//! exclude each other, the report of a rebalance that is running, and the space of the pools.
use super::admin_support::{host_of, lose_drives};
use super::server::TestServer;
use crate::admin_types;
use crate::cmd::node;
use crate::cmd::peer_rest_server::reply;
use crate::cmd::rebalance_admin::{RebalancePoolSpace, RebalanceReport, go_float_to_duration, pool_space};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_services::cmd::{
    BatchPolicySnapshotHandle, BucketConfigUpdates, ErasureServerPools, ExpiryOp,
    PoolDecommissionControl, RebalStatus, RebalanceInfo, RebalanceMeta, RebalanceStats,
    RemoteTargetAdministration, ReplicationStatsUpdates, ReplicationWorkerOperation, done, pools,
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
use s3lite_time::Timestamp;
use s3lite_testkit::http_server::{HttpServer, Resp};

/// The first node of the first pool is another node, the one that answers `answer`.
fn first_node_elsewhere(server: &TestServer, answer: &'static str) -> HttpServer {
    let node = HttpServer::start(move |_, _| Resp::text(202, answer));
    super::admin_support::proxy_to(server.app, &node);
    let mut pools = server.app.cells.rt.endpoints.write();
    pools.0[0].endpoints[0].url.host = host_of(&node);
    pools.0[0].endpoints[0].is_local = false;
    node
}

fn disk(pool_index: i64, available_space: u64, total_space: u64) -> admin_types::Disk {
    admin_types::Disk { pool_index, available_space, total_space, ..Default::default() }
}

fn stats(participating: bool, start: Timestamp, end: Timestamp) -> RebalanceStats {
    RebalanceStats { participating, init_capacity: 100, init_free_space: 20, bytes: 10, num_objects: 3, info: RebalanceInfo { start_time: start, end_time: end, status: RebalStatus(1) }, ..Default::default() }
}

#[test]
fn a_float_outside_the_range_of_a_duration_is_the_smallest_duration() {
    assert_eq!(go_float_to_duration(f64::NAN), i64::MIN);
    assert_eq!(go_float_to_duration(1e30), i64::MIN);
    assert_eq!(go_float_to_duration(-1e30), i64::MIN);
    assert_eq!(go_float_to_duration(9_223_372_036_854_775_808.0), i64::MIN);
    assert_eq!(go_float_to_duration(12.9), 12);
    assert_eq!(go_float_to_duration(-12.9), -12);
}

#[test]
fn the_space_of_a_pool_is_what_its_drives_report_and_a_drive_of_no_pool_counts_for_none() {
    let space = pool_space(&[disk(0, 10, 100), disk(1, 5, 50), disk(0, 20, 200), disk(-1, 7, 70), disk(2, 9, 90)], 2);
    assert_eq!(space.iter().map(|pool| (pool.available, pool.total)).collect::<Vec<_>>(), [(30, 300), (5, 50)]);
}

#[test]
fn a_pool_of_a_rebalance_shows_its_progress_until_the_rebalance_stops() {
    let now = Timestamp::now();
    let started = now - chrono::Duration::seconds(10);
    let finished = started + chrono::Duration::seconds(4);
    let metadata = RebalanceMeta { percent_free_goal: 0.5, ..Default::default() };
    let mut report = RebalanceReport { metadata: &metadata, space: vec![RebalancePoolSpace { available: 25, total: 100 }; 3], stop_time: Timestamp::default() };
    let running = report.pool_status(0, &stats(true, started, Timestamp::default()));
    assert_eq!((running.id, running.status.as_str(), running.used, running.progress.num_objects), (0, "Started", 0.75, 3));
    assert!(running.progress.eta > 0 && running.progress.elapsed > 0, "{:?}", running.progress);
    let idle = report.pool_status(1, &stats(false, started, Timestamp::default()));
    assert_eq!((idle.progress.num_objects, idle.progress.elapsed), (0, 0), "a pool that does not take part has no progress");
    let done = report.pool_status(2, &stats(true, started, finished));
    assert_eq!((done.progress.eta, done.progress.elapsed), (0, 4_000_000_000));
    let after_the_stop = report.pool_status(0, &stats(true, started, Timestamp::default()));
    assert_eq!((after_the_stop.progress.eta, after_the_stop.progress.elapsed), (0, 4_000_000_000), "a stopped rebalance stops the clock of the pools after it");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_pool_calls_are_not_served_with_the_legacy_arguments() {
    let server = TestServer::start("pools-legacy").await;
    server.app.cells.rt.endpoints.write().0[0].legacy = true;
    let mut seen = Vec::new();
    for (method, path) in [("GET", "/api/v1/pools"), ("GET", "/api/v1/pools/0?by-id=true"), ("POST", "/api/v1/pools/0/decommission?by-id=true"), ("DELETE", "/api/v1/pools/0/decommission?by-id=true")] {
        seen.push((path, server.send(server.call(method, path)).await.status));
    }
    assert!(seen.iter().all(|(_, status)| *status == 501), "{seen:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_decommission_of_a_pool_of_another_node_is_asked_of_that_node() {
    let server = TestServer::start_pools("pools-decommission-proxy", 2).await;
    let node = first_node_elsewhere(&server, "decommissioned over there");
    let started = server.post("/api/v1/pools/0/decommission?by-id=true", "").await;
    assert_eq!((started.status, started.text().as_str()), (202, "decommissioned over there"));
    let canceled = server.delete("/api/v1/pools/0/decommission?by-id=true").await;
    assert_eq!((canceled.status, canceled.text().as_str()), (202, "decommissioned over there"));
    assert_eq!(node.requests().iter().map(|request| request.method.as_str()).collect::<Vec<_>>(), ["POST", "DELETE"]);
    server.app.cells.rt.proxy_endpoints.write().clear();
    let unreachable = server.delete("/api/v1/pools/0/decommission?by-id=true").await;
    assert_eq!(unreachable.status, 500, "a node that is not among the proxy endpoints is not asked: {}", unreachable.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_rebalance_is_coordinated_by_the_first_node_of_the_first_pool() {
    let server = TestServer::start_pools("pools-rebalance-proxy", 2).await;
    let node = first_node_elsewhere(&server, "rebalanced over there");
    for (method, path) in [("POST", "/api/v1/rebalance"), ("GET", "/api/v1/rebalance")] {
        let reply = server.send(server.call(method, path)).await;
        assert_eq!((reply.status, reply.text().as_str()), (202, "rebalanced over there"), "{method}");
    }
    assert_eq!(node.requests().len(), 2);
    server.app.cells.rt.proxy_endpoints.write().clear();
    let local = server.get("/api/v1/rebalance").await;
    assert_eq!(local.status, 404, "a coordinator that cannot be reached is not asked: {}", local.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_decommission_and_a_rebalance_exclude_each_other() {
    let server = TestServer::start_pools("pools-exclusive", 2).await;
    server.make_bucket("docs").await;
    let objects = server.objects();
    let pools = objects.as_any().downcast_ref::<ErasureServerPools>().expect("the pools");
    let pool_stats = vec![Some(stats(true, Timestamp::now(), Timestamp::default())), Some(stats(false, Timestamp::now(), Timestamp::default()))];
    *pools.rebal_meta.write() = Some(RebalanceMeta { id: "rebalance-id".to_string(), percent_free_goal: 0.5, pool_stats, ..Default::default() });
    let refused_decommission = server.post("/api/v1/pools/1/decommission?by-id=true", "").await;
    assert_eq!(refused_decommission.status, 409, "{}", refused_decommission.text());
    let refused_rebalance = server.post("/api/v1/rebalance", "").await;
    assert_eq!(refused_rebalance.status, 409, "{}", refused_rebalance.text());
    assert_eq!(server.delete("/api/v1/rebalance").await.status, 200);
    let started = server.post("/api/v1/pools/1/decommission?by-id=true", "").await;
    assert_eq!(started.status, 200, "{}", started.text());
    let refused = server.post("/api/v1/rebalance", "").await;
    assert_eq!(refused.status, 400, "{}", refused.text());
    assert!(refused.text().contains("ecommission"), "{}", refused.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rebalance_and_a_decommission_need_the_pool_to_take_writes() {
    let server = TestServer::start_pools("pools-read-only", 2).await;
    server.make_bucket("docs").await;
    lose_drives(&server, 0, 2).await;
    let rebalance = server.post("/api/v1/rebalance", "").await;
    assert_eq!(rebalance.status / 100, 5, "{}", rebalance.text());
    let decommission = server.post("/api/v1/pools/1/decommission?by-id=true", "").await;
    assert_eq!(decommission.status / 100, 5, "{}", decommission.text());
    let canceled = server.delete("/api/v1/pools/1/decommission?by-id=true").await;
    assert!(canceled.status >= 400, "{}", canceled.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rebalance_that_cannot_be_read_is_not_reported() {
    let server = TestServer::start_pools("pools-unreadable", 2).await;
    server.make_bucket("docs").await;
    lose_drives(&server, 0, 3).await;
    let mut seen = Vec::new();
    for (method, path) in [("GET", "/api/v1/rebalance"), ("DELETE", "/api/v1/rebalance")] {
        seen.push((method, path, server.send(server.call(method, path)).await.status));
    }
    assert_eq!(seen, [("GET", "/api/v1/rebalance", 503), ("DELETE", "/api/v1/rebalance", 200)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pool_that_is_named_by_an_index_outside_the_pools_is_not_found() {
    let server = TestServer::start_pools("pools-index", 2).await;
    for path in ["/api/v1/pools/2?by-id=true", "/api/v1/pools/-1?by-id=true", "/api/v1/pools/1?by-id=true"] {
        let status = server.get(path).await.status;
        assert_eq!(status, if path.contains("/1?") { 200 } else { 400 }, "{path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rebalance_needs_the_list_of_buckets() {
    let server = TestServer::start_pools("pools-no-buckets", 2).await;
    super::faulty_objects::FaultyObjects::install(server.app).fail("list_buckets");
    let refused = server.post("/api/v1/rebalance", "").await;
    assert_eq!(refused.status / 100, 5, "{}", refused.text());
}
