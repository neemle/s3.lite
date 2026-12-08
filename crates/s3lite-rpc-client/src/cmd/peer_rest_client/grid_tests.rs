use super::*;
use crate::admin_types;
use crate::internal::grid;
use crate::pkg::net;
use crate::rpc_test_support::{endpoint, health_transport, ok, GridPair, TestHost, LOCAL, PEER, PEER_HOST};
use crate::{DefaultRpcClientHost, RpcClientHost};
use s3lite_rpc_proto::cmd::*;
use s3lite_types::cmd::{BucketStats, BucketStatsMap};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const BUCKET: &str = "report-archive";
const POLICY: &str = "records-read";
const USER: &str = "record-reader";
const GROUP: &str = "readers";
const SERVICE_ACCOUNT: &str = "record-agent";

pub(super) fn peer(pair: &GridPair, remote: &str) -> PeerRESTClient {
    let host = Arc::new(TestHost { grid: pair.client.clone(), transport: None });
    new_peer_rest_client(&net::parse_host(PEER_HOST).unwrap(), remote, host)
}

type Mutation = grid::SingleHandler<grid::MSS, grid::NoPayload>;

fn register_mutation(pair: &GridPair, handler: &Mutation, expected: &[(&'static str, &'static str)]) {
    let expected = expected.to_vec();
    handler.register_handler(&pair.peer, Arc::new(move |request| {
        for (key, value) in &expected {
            assert_eq!(request.get_value(key), *value);
        }
        ok(grid::new_no_payload())
    }), &[]).unwrap();
}

#[tokio::test]
async fn identity_and_policy_notifications_use_the_service_user_group_and_policy_parameters() {
    let pair = GridPair::connected().await;
    register_mutation(&pair, &DELETE_USER_RPC, &[(PEER_REST_USER, USER)]);
    register_mutation(&pair, &LOAD_USER_RPC, &[(PEER_REST_USER, USER), (PEER_REST_USER_TEMP, "true")]);
    register_mutation(&pair, &LOAD_GROUP_RPC, &[(PEER_REST_GROUP, GROUP)]);
    for handler in [&*DELETE_SVC_ACT_RPC, &*LOAD_SVC_ACT_RPC] {
        register_mutation(&pair, handler, &[(PEER_REST_USER, SERVICE_ACCOUNT)]);
    }
    for handler in [&*LOAD_POLICY_RPC, &*DELETE_POLICY_RPC] {
        register_mutation(&pair, handler, &[(PEER_REST_POLICY, POLICY)]);
    }
    register_mutation(&pair, &LOAD_POLICY_MAPPING_RPC, &[
        (PEER_REST_USER_OR_GROUP, GROUP), (PEER_REST_USER_TYPE, "1"), (PEER_REST_IS_GROUP, "true"),
    ]);
    let client = peer(&pair, PEER);
    client.delete_user(&pair.ctx, USER).await.unwrap();
    client.load_user_by_access_key(&pair.ctx, USER, true).await.unwrap();
    client.load_group(&pair.ctx, GROUP).await.unwrap();
    client.delete_service_account(&pair.ctx, SERVICE_ACCOUNT).await.unwrap();
    client.load_service_account(&pair.ctx, SERVICE_ACCOUNT).await.unwrap();
    client.load_policy(&pair.ctx, POLICY).await.unwrap();
    client.delete_policy(&pair.ctx, POLICY).await.unwrap();
    client.load_policy_mapping(&pair.ctx, GROUP, 1, true).await.unwrap();
}

async fn reload_metadata(client: &PeerRESTClient, ctx: &grid::Ctx) {
    client.load_bucket_metadata(ctx, BUCKET).await.unwrap();
    client.delete_bucket_metadata(ctx, BUCKET).await.unwrap();
    client.reload_site_replication_config(ctx).await.unwrap();
    client.reload_pool_meta(ctx).await.unwrap();
    client.stop_rebalance(ctx).await.unwrap();
    client.load_transition_tier_config(ctx).await.unwrap();
    client.load_rebalance_meta(ctx, true).await.unwrap();
    client.delete_upload_id(ctx, "upload-42").await.unwrap();
}

#[tokio::test]
async fn metadata_reloads_carry_the_required_arguments_and_tolerate_a_missing_grid_connection() {
    let pair = GridPair::connected().await;
    for handler in [&*LOAD_BUCKET_METADATA_RPC, &*DELETE_BUCKET_METADATA_RPC] {
        register_mutation(&pair, handler, &[(PEER_REST_BUCKET, BUCKET)]);
    }
    for handler in [&*RELOAD_SITE_REPLICATION_CONFIG_RPC, &*RELOAD_POOL_META_RPC, &*STOP_REBALANCE_RPC, &*LOAD_TRANSITION_TIER_CONFIG_RPC] {
        register_mutation(&pair, handler, &[]);
    }
    register_mutation(&pair, &LOAD_REBALANCE_META_RPC, &[(PEER_REST_START_REBALANCE, "true")]);
    register_mutation(&pair, &CLEANUP_UPLOAD_ID_CACHE_META_RPC, &[(PEER_REST_UPLOAD_ID, "upload-42")]);
    reload_metadata(&peer(&pair, PEER), &pair.ctx).await;
    reload_metadata(&peer(&pair, "http://missing-peer.example:9000"), &pair.ctx).await;
}

fn register_info<T>(pair: &GridPair, handler: &grid::SingleHandler<grid::MSS, grid::JSON<T>>, info: T)
where
    T: Clone + Default + serde::Serialize + serde::de::DeserializeOwned + Send + Sync + 'static,
{
    handler.register_handler(&pair.peer, Arc::new(move |_| {
        let mut response = grid::new_json_pool::<T>().new_json();
        response.set(Some(Box::new(info.clone())));
        ok(response)
    }), &[]).unwrap();
}

#[tokio::test]
async fn node_information_calls_return_their_typed_reports() {
    let pair = GridPair::connected().await;
    let cpu = admin_types::CPU { model_name: "archive worker".into(), ..Default::default() };
    register_info(&pair, &GET_CP_US_HANDLER, admin_types::CPUs { cp_us: vec![cpu], ..Default::default() });
    register_info(&pair, &GET_NET_INFO_RPC, admin_types::NetInfo::default());
    register_info(&pair, &GET_PARTITIONS_RPC, admin_types::Partitions::default());
    register_info(&pair, &GET_OS_INFO_RPC, admin_types::OSInfo::default());
    register_info(&pair, &GET_SYS_SERVICES_RPC, admin_types::SysServices::default());
    register_info(&pair, &GET_SYS_ERRORS_RPC, admin_types::SysErrors::default());
    register_info(&pair, &GET_MEM_INFO_RPC, admin_types::MemInfo::default());
    register_info(&pair, &GET_PROC_INFO_RPC, admin_types::ProcInfo::default());
    register_info(&pair, &GET_BACKGROUND_HEAL_STATUS_RPC, admin_types::BgHealState::default());

    let client = peer(&pair, PEER);
    assert_eq!(client.get_cp_us(&pair.ctx).await.unwrap().cp_us[0].model_name, "archive worker");
    assert_eq!(client.get_net_info(&pair.ctx).await.unwrap(), admin_types::NetInfo::default());
    assert_eq!(client.get_partitions(&pair.ctx).await.unwrap(), admin_types::Partitions::default());
    assert_eq!(client.get_os_info(&pair.ctx).await.unwrap(), admin_types::OSInfo::default());
    assert_eq!(client.get_se_linux_info(&pair.ctx).await.unwrap(), admin_types::SysServices::default());
    assert_eq!(client.get_sys_errors(&pair.ctx).await.unwrap(), admin_types::SysErrors::default());
    assert_eq!(client.get_mem_info(&pair.ctx).await.unwrap(), admin_types::MemInfo::default());
    assert_eq!(client.get_proc_info(&pair.ctx).await.unwrap(), admin_types::ProcInfo::default());
    client.background_heal_status(&pair.ctx).await.unwrap();
}

fn register_metrics(pair: &GridPair) {
    LOCAL_STORAGE_INFO_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!(request.get_value(PEER_REST_METRICS), "true");
        ok(ADMIN_TYPES_STORAGE_INFO.new_json())
    }), &[]).unwrap();
    SERVER_INFO_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!(request.get_value(PEER_REST_METRICS), "false");
        ok(ADMIN_TYPES_SERVER_PROPERTIES.new_json())
    }), &[]).unwrap();
    GET_BUCKET_STATS_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!(request.get_value(PEER_REST_BUCKET), BUCKET);
        ok(BucketStats { uptime: 9, ..Default::default() })
    }), &[]).unwrap();
    GET_ALL_BUCKET_STATS_RPC.register_handler(&pair.peer, Arc::new(|_| {
        let stats = HashMap::from([(BUCKET.into(), BucketStats { uptime: 42, ..Default::default() })]);
        ok(BucketStatsMap { stats, ..Default::default() })
    }), &[]).unwrap();
    GET_BANDWIDTH_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!(request.get_all_values().0[PEER_REST_BUCKETS], [BUCKET, "backup"]);
        ok(crate::internal::bucket::bandwidth::BucketBandwidthReport::default())
    }), &[]).unwrap();
}

#[tokio::test]
async fn metric_requests_encode_bucket_filters_and_deliver_statistics() {
    let pair = GridPair::connected().await;
    register_metrics(&pair);
    let client = peer(&pair, PEER);
    let ctx = &pair.ctx;
    assert_eq!(client.string(), PEER_HOST);
    assert!(client.is_online());
    client.local_storage_info(ctx, true).await.unwrap();
    client.server_info(ctx, false).await.unwrap();
    assert_eq!(client.get_bucket_stats(ctx, BUCKET).await.unwrap().uptime, 9);
    assert_eq!(client.get_all_bucket_stats(ctx).await.unwrap().stats[BUCKET].uptime, 42);
    let report = client.monitor_bandwidth(ctx, vec![BUCKET.into(), "backup".into()]).await.unwrap();
    assert!(report.bucket_stats.is_empty());
    client.close().unwrap();
    assert!(client.is_online());
    assert!(!peer(&pair, "").is_online());
}

#[tokio::test]
async fn system_config_adds_round_trip_time_when_the_peer_supplies_time_information() {
    let pair = GridPair::connected().await;
    let call = AtomicUsize::new(0);
    GET_SYS_CONFIG_RPC.register_handler(&pair.peer, Arc::new(move |_| {
        let mut response = ADMIN_TYPES_SYS_CONFIG.new_json();
        let config = match call.fetch_add(1, Ordering::Relaxed) {
            0 => HashMap::from([("time-info".into(), serde_json::json!({"time_zone": "UTC", "roundtrip_duration": -1}))]),
            1 => HashMap::from([("time-info".into(), serde_json::json!("legacy reply"))]),
            2 => HashMap::new(),
            _ => return (response, Some(grid::RemoteErr("system config unavailable".into()))),
        };
        response.set(Some(Box::new(admin_types::SysConfig { config, ..Default::default() })));
        ok(response)
    }), &[]).unwrap();

    let client = peer(&pair, PEER);
    let first = client.get_sys_config(&pair.ctx).await.unwrap();
    assert_eq!(first.config["time-info"]["time_zone"], "UTC");
    assert!(first.config["time-info"]["roundtrip_duration"].as_i64().unwrap() >= 0);
    let second = client.get_sys_config(&pair.ctx).await.unwrap();
    assert_eq!(second.config["time-info"], "legacy reply");
    assert!(client.get_sys_config(&pair.ctx).await.unwrap().config.is_empty());
    assert!(client.get_sys_config(&pair.ctx).await.unwrap_err().to_string().contains("system config unavailable"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_http_peer_health_probe_detects_transport_failures_and_drains_success() {
    let pair = GridPair::connected().await;
    let peer_host = net::parse_host(PEER_HOST).unwrap();
    let health_path = concat!("/s3lite/peer/v39", "/health");
    let healthy = Arc::new(TestHost { grid: pair.client.clone(), transport: Some(health_transport(health_path, 200, "healthy")) });
    let peer = new_peer_rest_client(&peer_host, PEER, healthy);
    assert!(peer.rest_client.health_check_fn().await);

    let mut unavailable = crate::internal::http::Transport::default();
    unavailable.dial_context = Some(Arc::new(|_, _, _| Box::pin(async {
        Err(std::io::Error::from(std::io::ErrorKind::ConnectionRefused).into())
    })));
    let offline = Arc::new(TestHost { grid: pair.client.clone(), transport: Some(Arc::new(unavailable)) });
    let peer = new_peer_rest_client(&peer_host, PEER, offline);
    assert!(!peer.rest_client.health_check_fn().await);
}

struct HttpsHost;

impl RpcClientHost for HttpsHost {
    fn is_tls(&self) -> bool {
        true
    }
}

#[tokio::test]
async fn peer_lists_keep_the_local_slot_and_share_the_clients_with_the_remote_list() {
    use s3lite_types::cmd::endpoint::{EndpointServerPools, Endpoints, PoolEndpoints};
    let pair = GridPair::connected().await;
    let mut local = endpoint();
    local.url.host = LOCAL.strip_prefix("http://").unwrap().into();
    local.is_local = true;
    let pools = EndpointServerPools(vec![PoolEndpoints { endpoints: Endpoints(vec![endpoint(), local]), ..Default::default() }]);
    let host = Arc::new(TestHost { grid: pair.client.clone(), transport: None });
    let (remote, all) = new_peer_rest_clients(&pools, host.clone());
    assert!(all[0].is_none());
    assert_eq!(remote[0].string(), PEER_HOST);
    assert!(Arc::ptr_eq(&remote[0], all[1].as_ref().unwrap()));
    let (local_remote, local_all) = new_peer_rest_clients(&pools, Arc::new(DefaultRpcClientHost));
    assert!(local_remote.is_empty() && local_all.is_empty());
    let (starting_remote, starting_all) = new_peer_rest_clients(&EndpointServerPools::default(), host);
    assert!(starting_remote.is_empty() && starting_all.is_empty());

    let tls = new_peer_rest_client(&net::parse_host(PEER_HOST).unwrap(), PEER, Arc::new(HttpsHost));
    assert_eq!(tls.rest_client.url.scheme(), "https");
    assert!(!tls.is_online());
}

#[tokio::test]
async fn exported_service_signals_use_the_registered_grid_method() {
    let pair = GridPair::connected().await;
    register_mutation(&pair, &SIGNAL_SERVICE_RPC, &[(PEER_REST_SIGNAL, "0"), (PEER_REST_DRY_RUN, "true")]);
    let connection = pair.client.connection(PEER);
    let request = grid::new_mss_with(HashMap::from([(PEER_REST_SIGNAL.into(), "0".into()), (PEER_REST_DRY_RUN.into(), "true".into())]));
    SIGNAL_SERVICE_RPC.call(pair.ctx.clone(), as_requester(&connection), request).await.unwrap();
}
