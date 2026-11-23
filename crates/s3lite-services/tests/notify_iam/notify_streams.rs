//! The calls of the notification system that merge streams of the peers (metrics) or run a measurement on the peers and the
//! node (speed tests, network performance): what is merged, which peers are left out, how a failing peer is reported.
use crate::cluster::Cluster;
use crate::common::ctx;
use s3lite_grid::internal::grid;
use s3lite_rpc_proto::cmd::{
    PEER_REST_BUCKET, PEER_REST_METHOD_DRIVE_SPEED_TEST, PEER_REST_METHOD_NETPERF,
    PEER_REST_METHOD_SPEED_TEST, PEER_REST_SIZE,
};
use s3lite_services::admin_types;
use s3lite_iam::{AuthPorts, IamStoreSlots};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_client::cmd::peer_rest_client::rest;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_service_core::cmd::{
    BucketMetadataRegistry, GET_PEER_BUCKET_METRICS_RPC, GET_PEER_METRICS_RPC,
    GET_RESOURCE_METRICS_RPC, MetricDescription, MetricV2, SpeedTestOpts, SpeedTestResult, buckets,
};
use s3lite_service_core::cmd::hub_ports::{
    ClusterDiagnostics, ClusterMetricStreams, ServerOptions, SiteReplicationStartup,
};
use s3lite_service_core::cmd::peer_rest_client::PeerRESTClientRoot;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::s3_client as s3c;
use s3lite_services::s3_client::pkg::credentials;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

fn metrics(names: &[String]) -> Vec<MetricV2> {
    names.iter().map(|name| MetricV2 { description: MetricDescription { name: name.clone().into(), ..Default::default() }, ..Default::default() }).collect()
}

fn answer_of(items: Vec<MetricV2>) -> grid::Array<MetricV2> {
    let mut answer = grid::Array { pool: grid::new_array_of(MetricV2::default), val: None };
    answer.append(items);
    answer
}

fn names_of(peer: usize, count: usize) -> Vec<String> {
    (0..count).map(|number| format!("peer-{peer}-metric-{number}")).collect()
}

async fn drain(mut receiver: mpsc::Receiver<MetricV2>) -> Vec<String> {
    let mut names = Vec::new();
    while let Some(metric) = receiver.recv().await {
        names.push(metric.description.name.to_string());
    }
    names.sort();
    names
}

fn expected(peers: &[usize], count: usize) -> Vec<String> {
    let mut names: Vec<String> = peers.iter().flat_map(|peer| names_of(*peer, count)).collect();
    names.sort();
    names
}

#[tokio::test(flavor = "multi_thread")]
async fn the_metric_streams_of_the_peers_that_answered_are_merged_into_one_and_the_failed_peer_is_left_out() {
    let cluster = Cluster::start("s-metrics", 3).await;
    for peer in [0, 2] {
        cluster.answer(peer, &GET_RESOURCE_METRICS_RPC, "resource", move |_| Ok(answer_of(metrics(&names_of(peer, 2)))));
        cluster.answer(peer, &GET_PEER_METRICS_RPC, "cluster", move |_| Ok(answer_of(metrics(&names_of(peer, 3)))));
        cluster.answer(peer, &GET_PEER_BUCKET_METRICS_RPC, "bucket", move |_| Ok(answer_of(metrics(&names_of(peer, 1)))));
    }
    // the second peer has no handler for any of them
    let (sys, ctx) = (cluster.sys(), ctx());

    let resource = sys.get_resource_metrics(&ctx).await.expect("a stream");
    assert_eq!(drain(resource).await, expected(&[0, 2], 2));
    let cluster_wide = sys.get_cluster_metrics(&ctx).await.expect("a stream");
    assert_eq!(drain(cluster_wide).await, expected(&[0, 2], 3));
    let buckets = sys.get_bucket_metrics(&ctx).await.expect("a stream");
    assert_eq!(drain(buckets).await, expected(&[0, 2], 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_caller_that_gives_up_stops_the_merge_of_the_metric_streams() {
    let cluster = Cluster::start("s-metrics-cancel", 2).await;
    cluster.answer_all(&GET_RESOURCE_METRICS_RPC, "resource", |peer| Ok(answer_of(metrics(&names_of(peer, 50)))));
    let caller = ctx();

    let mut stream = cluster.sys().get_resource_metrics(&caller).await.expect("a stream");
    // nobody reads: the forwarders of the peers wait to hand over their next metric
    tokio::time::sleep(Duration::from_millis(300)).await;
    caller.cancel();
    let mut rest = 0;
    while stream.recv().await.is_some() {
        rest += 1;
    }

    assert!(rest < 99, "the merge went on after the caller gave up: {rest} more metrics");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_netperf_of_every_peer_and_the_node_is_returned_with_the_endpoint_that_measured_it() {
    let cluster = Cluster::start("s-netperf", 2).await;
    *cluster.server.app.cells.rt.local_node_name.write() = "node-a:9000".to_string();
    let reported = admin_types::NetperfNodeResult { tx: 1000, rx: 2000, ..Default::default() };
    let mut body = Vec::new();
    s3lite_rpc_client::gob::new_encoder(&mut body).encode_value(&reported).expect("the result of a peer");
    cluster.rest_answer(0, PEER_REST_METHOD_NETPERF, 200, body);
    // the second peer does not serve the measurement

    let results = cluster.sys().netperf(&ctx(), Duration::from_millis(200)).await;

    assert_eq!(results.len(), 3, "two peers and the node");
    let addresses = cluster.addresses();
    assert_eq!((results[0].endpoint.as_str(), results[0].tx, results[0].rx), (format!("http://{}", addresses[0]).as_str(), 1000, 2000));
    assert_eq!(results[1].endpoint, format!("http://{}", addresses[1]));
    assert!(!results[1].error.is_empty(), "the peer that could not be measured says why");
    assert_eq!(results[2].endpoint, "http://node-a:9000", "the node comes last");
    assert_eq!(cluster.peers[0].rest_requests.lock().unwrap().iter().filter(|request| request.path().ends_with(PEER_REST_METHOD_NETPERF)).count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_object_speed_test_of_every_peer_and_the_node_is_returned_and_a_failed_test_carries_its_error() {
    let cluster = Cluster::start("s-speed", 2).await;
    *cluster.server.app.cells.rt.local_node_name.write() = "node-a:9000".to_string();
    let mut body = vec![0u8];
    s3lite_rpc_client::gob::new_encoder(&mut body).encode_value(&SpeedTestResult { uploads: 7, downloads: 9, ..Default::default() }).expect("the result of a peer");
    cluster.rest_answer(0, PEER_REST_METHOD_SPEED_TEST, 200, body);
    cluster.rest_answer(1, PEER_REST_METHOD_SPEED_TEST, 200, b"\x01the bucket is missing".to_vec());
    let closed_port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let client_options = s3c::Options { creds: credentials::new_static_v4("speed-access", "speed-secret-key", ""), transport: cluster.server.app.repl.remote_target_transport.read().clone(), region: "us-east-1".to_string(), max_retries: s3c::NO_RETRIES, ..Default::default() };
    *cluster.server.app.cells.rt.srv_client.write() = Some(Arc::new(s3c::new(&format!("127.0.0.1:{closed_port}"), &client_options).expect("a client")));
    let options = SpeedTestOpts { object_size: 1024, concurrency: 1, concurrency_start: 1, duration: Duration::from_millis(200), bucket_name: "speed".to_string(), ..Default::default() };

    let results = cluster.sys().speed_test(&ctx(), options).await;

    assert_eq!(results.len(), 3, "two peers and the node");
    let addresses = cluster.addresses();
    assert_eq!((results[0].endpoint.as_str(), results[0].uploads, results[0].downloads), (format!("http://{}", addresses[0]).as_str(), 7, 9));
    assert_eq!(results[1].endpoint, format!("http://{}", addresses[1]));
    assert!(results[1].error.contains("the bucket is missing"), "{}", results[1].error);
    assert_eq!(results[2].endpoint, "http://node-a:9000", "the node comes last");
    assert!(!results[2].error.is_empty(), "the node that could not reach its own server says so");
    let asked = cluster.peers[0].rest_requests.lock().unwrap().iter().find(|request| request.path().ends_with(PEER_REST_METHOD_SPEED_TEST)).cloned().expect("the peer was asked");
    assert_eq!(asked.query(PEER_REST_BUCKET).as_deref(), Some("speed"));
    assert_eq!(asked.query(PEER_REST_SIZE).as_deref(), Some("1024"));

    cluster.server.app.cells.rt.is_tls.store(true, std::sync::atomic::Ordering::SeqCst);
    let secure = cluster.sys().speed_test(&ctx(), SpeedTestOpts { duration: Duration::from_millis(100), concurrency: 1, concurrency_start: 1, object_size: 1024, bucket_name: "speed".to_string(), ..Default::default() }).await;
    assert_eq!(secure.iter().map(|result| result.endpoint.clone()).collect::<Vec<_>>(), vec![format!("https://{}", addresses[0]), format!("https://{}", addresses[1]), "https://node-a:9000".to_string()], "a cluster that speaks TLS names its nodes with https")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_drive_speed_test_streams_the_result_of_every_peer_and_of_the_node() {
    let cluster = Cluster::start("s-drive-speed", 2).await;
    let mut body = vec![0u8];
    let reported = admin_types::DriveSpeedTestResult { endpoint: "http://peer-0".to_string(), version: "test".to_string(), ..Default::default() };
    s3lite_rpc_client::gob::new_encoder(&mut body).encode_value(&reported).expect("the result of a peer");
    cluster.rest_answer(0, PEER_REST_METHOD_DRIVE_SPEED_TEST, 200, body);
    cluster.rest_answer(1, PEER_REST_METHOD_DRIVE_SPEED_TEST, 200, b"\x01the drive is full".to_vec());
    let options = admin_types::DriveSpeedTestOpts { serial: true, block_size: 4096, file_size: 8192 };

    let mut stream = cluster.sys().drive_speed_test(&ctx(), options).await;
    let mut results = Vec::new();
    while let Some(result) = stream.recv().await {
        results.push(result);
    }

    assert_eq!(results.len(), 3, "two peers and the node");
    assert_eq!(results.iter().filter(|result| result.endpoint == "http://peer-0").count(), 1, "the answer of the first peer is passed on");
    assert_eq!(results.iter().filter(|result| result.error.contains("the drive is full")).count(), 1, "the failure of the second peer is a result with its error");
    let local: Vec<_> = results.iter().filter(|result| result.endpoint != "http://peer-0" && result.error.is_empty()).collect();
    assert_eq!(local.len(), 1, "the node measured its own drives");
    assert!(!local[0].drive_perf.is_empty(), "with a result for each of them");
    let query = cluster.peers[0].rest_requests.lock().unwrap().iter().find(|request| request.path().ends_with(PEER_REST_METHOD_DRIVE_SPEED_TEST)).cloned().expect("the peer was asked");
    assert_eq!((query.query("blocksize").as_deref(), query.query("filesize").as_deref(), query.query("serial").as_deref()), (Some("4096"), Some("8192"), Some("true")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_caller_that_gives_up_leaves_the_drive_speed_test_without_its_results() {
    let cluster = Cluster::start("s-drive-cancel", 1).await;
    let caller = ctx();
    caller.cancel();

    let mut stream = cluster.sys().drive_speed_test(&caller, admin_types::DriveSpeedTestOpts { serial: true, block_size: 4096, file_size: 4096 }).await;
    let drained = tokio::time::timeout(Duration::from_secs(30), async { while stream.recv().await.is_some() {} }).await;
    assert!(drained.is_ok(), "the stream of a canceled test ends");
}
