use crate::common::*;
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_proto::cmd::*;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid;
use s3lite_grid::internal::grid::{RemoteErr, SingleHandler, TestGrid, setup_test_grid};
use s3lite_http::internal::rest;
use s3lite_rpc_client::env::internode_transport;
use s3lite_rpc_client::gob;
use s3lite_types::cmd::{BucketStats, BucketStatsMap};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use crate::peer_calls::gob_answers::GobAnswers;

pub(super) fn peer_with(connection: Option<Arc<grid::Connection>>, rest_address: &str) -> PeerRESTClient {
    env();
    let url = url::Url::parse(&format!("http://{rest_address}/peer-test")).unwrap();
    PeerRESTClient {
        host: s3lite_kernel::domain::kernel::net::must_parse_host(rest_address),
        rest_client: Arc::new(rest::new_client(&url, internode_transport(&**env()), None)),
        grid_host: "http://127.0.0.1:9".into(),
        grid_conn: Box::new(move || connection.clone()),
    }
}

pub(super) async fn pair() -> (TestGrid, PeerRESTClient) {
    env();
    let grid = setup_test_grid(2).await.unwrap();
    let connection = grid.managers[0].connection(&grid.hosts[1]).unwrap();
    connection.wait_for_connect(Ctx::background()).await.unwrap();
    (grid, peer_with(Some(connection), "127.0.0.1:9"))
}

pub(super) fn gctx() -> grid::Ctx {
    grid::Ctx::from(Ctx::background().to_token())
}

// Serves a JSON info call of the far node: the default value, or the error `failure` holds.
fn serve_json<T>(grid: &TestGrid, rpc: &SingleHandler<grid::MSS, grid::JSON<T>>, pool: &Arc<grid::JSONPool<T>>, failure: &Arc<AtomicBool>, calls: &Arc<AtomicUsize>)
where
    T: Default + serde::Serialize + serde::de::DeserializeOwned + Clone + Send + Sync + 'static,
{
    let (pool, failure, calls) = (pool.clone(), failure.clone(), calls.clone());
    rpc.register_handler(
        &grid.managers[1],
        Arc::new(move |_request: &mut grid::MSS| {
            calls.fetch_add(1, Ordering::SeqCst);
            if failure.load(Ordering::SeqCst) {
                return (pool.new_json(), Some(RemoteErr("peer failed".to_string())));
            }
            (pool.new_json_with(Box::new(T::default())), None)
        }),
        &[],
    )
    .unwrap();
}

fn serve_info_calls(grid: &TestGrid, failure: &Arc<AtomicBool>, calls: &Arc<AtomicUsize>) {
    serve_json(grid, &LOCAL_STORAGE_INFO_RPC, &ADMIN_TYPES_STORAGE_INFO, failure, calls);
    serve_json(grid, &SERVER_INFO_RPC, &ADMIN_TYPES_SERVER_PROPERTIES, failure, calls);
    serve_json(grid, &GET_CP_US_HANDLER, &ADMIN_TYPES_CP_US, failure, calls);
    serve_json(grid, &GET_NET_INFO_RPC, &ADMIN_TYPES_NET_INFO, failure, calls);
    serve_json(grid, &GET_PARTITIONS_RPC, &ADMIN_TYPES_PARTITIONS, failure, calls);
    serve_json(grid, &GET_OS_INFO_RPC, &ADMIN_TYPES_OS_INFO, failure, calls);
    serve_json(grid, &GET_SYS_SERVICES_RPC, &ADMIN_TYPES_SYS_SERVICES, failure, calls);
    serve_json(grid, &GET_SYS_ERRORS_RPC, &ADMIN_TYPES_SYS_ERRORS, failure, calls);
    serve_json(grid, &GET_MEM_INFO_RPC, &ADMIN_TYPES_MEM_INFO, failure, calls);
    serve_json(grid, &GET_PROC_INFO_RPC, &ADMIN_TYPES_PROC_INFO, failure, calls);
    serve_json(grid, &GET_BACKGROUND_HEAL_STATUS_RPC, &ADMIN_TYPES_BG_HEAL_STATE, failure, calls);
}

async fn first_info_outcomes(client: &PeerRESTClient, ctx: &grid::Ctx) -> Vec<anyhow::Result<()>> {
    vec![
        client.local_storage_info(ctx, true).await.map(|_| ()),
        client.server_info(ctx, false).await.map(|_| ()),
        client.get_cp_us(ctx).await.map(|_| ()),
        client.get_net_info(ctx).await.map(|_| ()),
        client.get_partitions(ctx).await.map(|_| ()),
        client.get_os_info(ctx).await.map(|_| ()),
    ]
}

async fn second_info_outcomes(client: &PeerRESTClient, ctx: &grid::Ctx) -> Vec<anyhow::Result<()>> {
    vec![
        client.get_se_linux_info(ctx).await.map(|_| ()),
        client.get_sys_errors(ctx).await.map(|_| ()),
        client.get_mem_info(ctx).await.map(|_| ()),
        client.get_proc_info(ctx).await.map(|_| ()),
        client.background_heal_status(ctx).await.map(|_| ()),
    ]
}

async fn info_outcomes(client: &PeerRESTClient, ctx: &grid::Ctx) -> Vec<anyhow::Result<()>> {
    let mut outcomes = first_info_outcomes(client, ctx).await;
    outcomes.extend(second_info_outcomes(client, ctx).await);
    outcomes
}

fn check_info_outcomes(outcomes: Vec<anyhow::Result<()>>, failing: bool) {
    for outcome in outcomes {
        if failing {
            assert_eq!(grid::is_remote_err(&outcome.unwrap_err()), Some(RemoteErr("peer failed".to_string())));
        } else {
            outcome.unwrap();
        }
    }
}

fn serve_sys_config(grid: &TestGrid, answer: &Arc<Mutex<Option<admin_types::SysConfig>>>) {
    let current = answer.clone();
    GET_SYS_CONFIG_RPC
        .register_handler(
            &grid.managers[1],
            Arc::new(move |_: &mut grid::MSS| match current.lock().unwrap().clone() {
                Some(config) => (ADMIN_TYPES_SYS_CONFIG.new_json_with(Box::new(config)), None),
                None => (ADMIN_TYPES_SYS_CONFIG.new_json(), Some(RemoteErr("no config".to_string()))),
            }),
            &[],
        )
        .unwrap();
}

// the sys config call stamps the round trip into the time information the peer sent
async fn check_sys_config(grid: &TestGrid, client: &PeerRESTClient, ctx: &grid::Ctx) {
    let answer = Arc::new(Mutex::new(Some(admin_types::SysConfig::default())));
    answer.lock().unwrap().as_mut().unwrap().config.insert("time-info".to_string(), serde_json::to_value(admin_types::TimeInfo::default()).unwrap());
    serve_sys_config(grid, &answer);
    assert!(client.get_sys_config(ctx).await.unwrap().config.contains_key("time-info"));
    // time information that is none keeps what the peer sent
    answer.lock().unwrap().as_mut().unwrap().config.insert("time-info".to_string(), serde_json::json!("not a time"));
    assert_eq!(client.get_sys_config(ctx).await.unwrap().config["time-info"], serde_json::json!("not a time"));
    *answer.lock().unwrap() = Some(admin_types::SysConfig::default());
    assert!(client.get_sys_config(ctx).await.unwrap().config.is_empty());
    *answer.lock().unwrap() = None;
    assert!(client.get_sys_config(ctx).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_information_calls_return_what_the_peer_answers_and_its_errors() {
    let (grid, client) = pair().await;
    let (failure, calls) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)));
    serve_info_calls(&grid, &failure, &calls);
    let ctx = gctx();

    for round in 0..2 {
        failure.store(round == 1, Ordering::SeqCst);
        check_info_outcomes(info_outcomes(&client, &ctx).await, round == 1);
    }
    assert_eq!(calls.load(Ordering::SeqCst), 22);
    check_sys_config(&grid, &client, &ctx).await;
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bucket_statistics_and_bandwidth_come_from_typed_answers() {
    let (grid, client) = pair().await;
    let ctx = gctx();
    let seen = Arc::new(AtomicUsize::new(0));
    let counted = seen.clone();
    GET_BUCKET_STATS_RPC.register_handler(&grid.managers[1], Arc::new(move |request: &mut grid::MSS| ({ counted.fetch_add(request.get_value(PEER_REST_BUCKET).len(), Ordering::SeqCst); BucketStats::default() }, None)), &[]).unwrap();
    GET_ALL_BUCKET_STATS_RPC.register_handler(&grid.managers[1], Arc::new(|_: &mut grid::MSS| (BucketStatsMap::default(), None)), &[]).unwrap();
    GET_BANDWIDTH_RPC
        .register_handler(&grid.managers[1], Arc::new(|_: &mut grid::URLValues| (s3lite_kernel::internal::bucket::bandwidth::BucketBandwidthReport::default(), None)), &[])
        .unwrap();
    RELOAD_SITE_REPLICATION_CONFIG_RPC.register_handler(&grid.managers[1], Arc::new(|_: &mut grid::MSS| (grid::new_no_payload(), None)), &[]).unwrap();
    client.get_bucket_stats(&ctx, "photos").await.unwrap();
    assert_eq!(seen.load(Ordering::SeqCst), 6);
    client.get_all_bucket_stats(&ctx).await.unwrap();
    client.monitor_bandwidth(&ctx, vec!["a".into(), "b".into()]).await.unwrap();
    client.reload_site_replication_config(&ctx).await.unwrap();
    // without a connection the reload is a no-op, every other call fails
    let offline = peer_with(None, "127.0.0.1:9");
    offline.reload_site_replication_config(&ctx).await.unwrap();
    assert!(offline.get_bucket_stats(&ctx, "photos").await.is_err());
    grid.cleanup();
}

fn gob_bytes<T: serde::Serialize>(value: &T) -> Vec<u8> {
    let mut buffer = Vec::new();
    gob::new_encoder(&mut buffer).encode_value(value).unwrap();
    buffer
}

pub(super) fn profile_data() -> HashMap<String, Vec<u8>> {
    HashMap::from([("cpu".to_string(), b"profile".to_vec())])
}

pub(super) fn build_gob_answers(profiles: &HashMap<String, Vec<u8>>) -> GobAnswers {
    let speed = admin_types::DriveSpeedTestResult { version: "v".into(), endpoint: "node1".into(), ..Default::default() };
    let failed_speed = admin_types::DriveSpeedTestResult { error: "drive too slow".into(), ..Default::default() };
    let netperf = admin_types::NetperfNodeResult { endpoint: "node1".into(), tx: 5, rx: 6, ..Default::default() };
    let first = admin_types::ReplicationMRF { bucket: "b".into(), object: "o1".into(), ..Default::default() };
    let second = admin_types::ReplicationMRF { bucket: "b".into(), object: "o2".into(), ..Default::default() };
    GobAnswers {
        speed: gob_bytes(&speed),
        failed_speed: gob_bytes(&failed_speed),
        netperf: gob_bytes(&netperf),
        mrf: [gob_bytes(&first), gob_bytes(&second)].concat(),
        profiles: gob_bytes(profiles),
    }
}

fn failure_reply(mode: &str) -> Option<Reply> {
    match mode {
        "broken" => Some(Reply::ok(&[0xff, 0xff, 0xff])),
        // behind the filler protocol, but no gob
        "garbled" => Some(Reply::ok(&[32, 0, 0xff, 0xff, 0xff])),
        "error" => Some(Reply::status(500, "peer exploded")),
        _ => None,
    }
}

pub(super) fn gob_reply(answers: &GobAnswers, mode: &str, method: &str) -> Reply {
    if let Some(failure) = failure_reply(mode) {
        return failure;
    }
    let filled = |payload: &[u8]| Reply::ok(&[&[32u8, 0][..], payload].concat());
    match method {
        message if message == PEER_REST_METHOD_DRIVE_SPEED_TEST.trim_start_matches('/') => filled(if mode == "slow" { &answers.failed_speed } else { &answers.speed }),
        message if message == PEER_REST_METHOD_NETPERF.trim_start_matches('/') => Reply::ok(&answers.netperf),
        message if message == PEER_REST_METHOD_GET_REPLICATION_MRF.trim_start_matches('/') => Reply::ok(&answers.mrf),
        message if message == PEER_REST_METHOD_DOWNLOAD_PROFILING_DATA.trim_start_matches('/') => Reply::ok(&answers.profiles),
        _ => Reply::ok(&[]),
    }
}

pub(super) fn release_url() -> s3lite_urlkit::URL {
    s3lite_urlkit::URL { scheme: "https".into(), host: "dl.example.com".into(), path: "/s3lite".into(), ..Default::default() }
}

pub(super) fn binary_release(url: &s3lite_urlkit::URL) -> BinaryRelease<'_> {
    BinaryRelease { url, sha256_sum: &[1, 2, 3], release_info: "info" }
}

pub(super) async fn check_drive_speed_test(server: &FakeServer, client: &PeerRESTClient, ctx: &grid::Ctx) {
    let result = client.drive_speed_test(ctx, admin_types::DriveSpeedTestOpts { serial: true, block_size: 4096, file_size: 8192 }).await.unwrap();
    assert_eq!((result.version.as_str(), result.endpoint.as_str()), ("v", "node1"));
    let request = server.calls().into_iter().find(|call| call.path.ends_with(PEER_REST_METHOD_DRIVE_SPEED_TEST)).unwrap();
    assert_eq!((request.query.get("serial").map(String::as_str), request.query.get("blocksize").map(String::as_str)), (Some("true"), Some("4096")));
}

pub(super) async fn check_netperf_and_profiles(client: &PeerRESTClient, ctx: &grid::Ctx, profiles: &HashMap<String, Vec<u8>>) {
    let netperf_result = client.netperf(ctx, Duration::from_secs(3)).await.unwrap();
    assert_eq!((netperf_result.tx, netperf_result.rx), (5, 6));
    assert_eq!(&client.download_profile_data(ctx).await.unwrap(), profiles);
}

pub(super) async fn check_replication_mrf(client: &PeerRESTClient, ctx: &grid::Ctx) {
    let mut entries = client.get_replication_mrf(ctx, "b").await.unwrap();
    assert_eq!(entries.recv().await.unwrap().object, "o1");
    assert_eq!(entries.recv().await.unwrap().object, "o2");
    assert!(entries.recv().await.is_none());
}

pub(super) async fn check_simple_calls(client: &PeerRESTClient, ctx: &grid::Ctx) {
    client.start_profiling(ctx, "cpu").await.unwrap();
    client.commit_binary(ctx).await.unwrap();
    client.dev_null(ctx, rest::RequestBody::Buffer(bytes::Bytes::from_static(b"discarded"))).await.unwrap();
}

pub(super) async fn check_verify_binary(server: &FakeServer, client: &PeerRESTClient, ctx: &grid::Ctx, release: &BinaryRelease<'_>) {
    client.verify_binary(ctx, release, rest::RequestBody::Buffer(bytes::Bytes::from_static(b"binary"))).await.unwrap();
    let verify = server.calls().into_iter().find(|call| call.path.ends_with(PEER_REST_METHOD_VERIFY_BINARY)).unwrap();
    assert_eq!(verify.query.get(PEER_REST_SHA256_SUM).map(String::as_str), Some("010203"));
    assert_eq!(verify.body, b"binary");
}
