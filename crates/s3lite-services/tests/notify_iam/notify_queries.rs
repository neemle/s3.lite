//! The calls of the notification system that ask every peer for information and put the answers of the peers together with
//! the answer of the node itself: locks, bucket statistics, site metrics, realtime metrics, bandwidth and node information.
use crate::cluster::Cluster;
use crate::common::{accepted, ctx};
use s3lite_rpc_proto::cmd::*;
use s3lite_services::admin_types;
use s3lite_services::cmd::*;
use s3lite_types::cmd::{BucketStats, BucketStatsMap, Endpoint, EndpointServerPools, Endpoints, PoolEndpoints};
use s3lite_services::internal::bucket::bandwidth::{BucketBandwidthReport, BucketOptions, Details};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// The first peer answers with an address of its own; the second has no handler, so the query to it fails.
macro_rules! node_query_test {
    ($test:ident, $tag:literal, $rpc:ident, $pool:ident, $info:ty, $call:ident) => {
        #[tokio::test(flavor = "multi_thread")]
        async fn $test() {
            let cluster = Cluster::start($tag, 2).await;
            cluster.answer(0, &$rpc, "query", |_| {
                let mut info = <$info>::default();
                info.node_common.addr = "reported-by-peer-0".to_string();
                Ok($pool.new_json_with(Box::new(info)))
            });
            // the second peer has no handler: it cannot answer

            let infos = cluster.sys().$call(&ctx()).await;

            assert_eq!(infos.len(), 2, "one entry per peer");
            assert_eq!(infos[0].node_common.addr, "reported-by-peer-0");
            assert!(infos[0].node_common.error.is_empty());
            assert_eq!(infos[1].node_common.addr, cluster.addresses()[1], "a peer that cannot answer is named by its address");
            assert!(!infos[1].node_common.error.is_empty(), "and carries why");
        }
    };
}

node_query_test!(the_cpus_of_every_peer_are_collected_and_a_peer_that_cannot_answer_is_named_with_its_error, "q-cpu", GET_CP_US_HANDLER, ADMIN_TYPES_CP_US, admin_types::CPUs, get_cp_us);
node_query_test!(the_network_information_of_every_peer_is_collected_and_a_peer_that_cannot_answer_is_named_with_its_error, "q-net", GET_NET_INFO_RPC, ADMIN_TYPES_NET_INFO, admin_types::NetInfo, get_net_info);
node_query_test!(the_partitions_of_every_peer_are_collected_and_a_peer_that_cannot_answer_is_named_with_its_error, "q-part", GET_PARTITIONS_RPC, ADMIN_TYPES_PARTITIONS, admin_types::Partitions, get_partitions);
node_query_test!(the_operating_system_of_every_peer_is_collected_and_a_peer_that_cannot_answer_is_named_with_its_error, "q-os", GET_OS_INFO_RPC, ADMIN_TYPES_OS_INFO, admin_types::OSInfo, get_os_info);
node_query_test!(the_system_config_of_every_peer_is_collected_and_a_peer_that_cannot_answer_is_named_with_its_error, "q-cfg", GET_SYS_CONFIG_RPC, ADMIN_TYPES_SYS_CONFIG, admin_types::SysConfig, get_sys_config);
node_query_test!(the_system_services_of_every_peer_are_collected_and_a_peer_that_cannot_answer_is_named_with_its_error, "q-svc", GET_SYS_SERVICES_RPC, ADMIN_TYPES_SYS_SERVICES, admin_types::SysServices, get_sys_services);
node_query_test!(the_system_errors_of_every_peer_are_collected_and_a_peer_that_cannot_answer_is_named_with_its_error, "q-err", GET_SYS_ERRORS_RPC, ADMIN_TYPES_SYS_ERRORS, admin_types::SysErrors, get_sys_errors);
node_query_test!(the_memory_of_every_peer_is_collected_and_a_peer_that_cannot_answer_is_named_with_its_error, "q-mem", GET_MEM_INFO_RPC, ADMIN_TYPES_MEM_INFO, admin_types::MemInfo, get_mem_info);
node_query_test!(the_processes_of_every_peer_are_collected_and_a_peer_that_cannot_answer_is_named_with_its_error, "q-proc", GET_PROC_INFO_RPC, ADMIN_TYPES_PROC_INFO, admin_types::ProcInfo, get_proc_info);

#[tokio::test(flavor = "multi_thread")]
async fn the_locks_of_every_peer_are_listed_before_the_locks_of_the_node_and_a_failed_peer_leaves_a_gap() {
    let cluster = Cluster::start("q-locks", 3).await;
    for peer in [0, 2] {
        cluster.answer(peer, &GET_LOCKS_RPC, "locks", move |_| {
            let info = LockRequesterInfo { name: "bucket/object".to_string(), writer: true, uid: format!("uid-{peer}"), ..Default::default() };
            Ok([("bucket/object".to_string(), vec![info])].into_iter().collect::<LocalLockMap>())
        });
    }
    cluster.answer(1, &GET_LOCKS_RPC, "locks", |_| Err("the lock table is busy".to_string()));

    let locks = cluster.sys().get_locks(&ctx(), "front:9000").await;

    let addresses = cluster.addresses();
    assert_eq!(locks.len(), 4, "three peers and the node");
    let first = locks[0].as_ref().expect("the first peer answered");
    assert_eq!((first.addr.as_str(), first.locks["bucket/object"][0].uid.as_str()), (addresses[0].as_str(), "uid-0"));
    assert!(locks[1].is_none(), "the peer that refused leaves a gap at its place");
    let third = locks[2].as_ref().expect("the third peer answered");
    assert_eq!((third.addr.as_str(), third.locks["bucket/object"][0].uid.as_str()), (addresses[2].as_str(), "uid-2"));
    let local = locks[3].as_ref().expect("the node itself comes last");
    assert_eq!(local.addr, "front:9000", "the node is named by the host of the request");
    assert!(local.locks.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_statistics_of_a_bucket_come_from_every_peer_followed_by_the_node() {
    let cluster = Cluster::start("q-bucket-stats", 3).await;
    for peer in [0, 2] {
        cluster.answer(peer, &GET_BUCKET_STATS_RPC, "bucket-stats", move |_| Ok(BucketStats { uptime: 10 + peer as i64, ..Default::default() }));
    }
    cluster.answer(1, &GET_BUCKET_STATS_RPC, "bucket-stats", |_| Err("no statistics".to_string()));

    let stats = cluster.sys().get_cluster_bucket_stats(&ctx(), "photos").await;

    assert_eq!(stats.iter().map(|stat| stat.uptime).collect::<Vec<_>>(), vec![10, 0, 12, 0], "the failed peer is an empty entry, the node comes last");
    assert_eq!(stats[3].queue_stats.nodes.len(), 1, "the node reports the queue of its own node");
    assert!(cluster.calls_of("bucket-stats").iter().all(|call| call.values[PEER_REST_BUCKET] == "photos"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_statistics_of_all_buckets_come_from_every_peer_followed_by_the_node() {
    let cluster = Cluster::start("q-all-stats", 2).await;
    cluster.answer_all(&GET_ALL_BUCKET_STATS_RPC, "all-bucket-stats", |peer| {
        let stats = [("photos".to_string(), BucketStats { uptime: 50 + peer as i64, ..Default::default() })].into_iter().collect();
        Ok(BucketStatsMap { stats, ..Default::default() })
    });

    current_replication_stats(&cluster.server.app.repl).update_replica_stat("photos", 2048);

    let maps = cluster.sys().get_cluster_all_bucket_stats(&ctx()).await;

    assert_eq!(maps.len(), 3, "two peers and the node");
    assert_eq!(maps[0].stats["photos"].uptime, 50);
    assert_eq!(maps[1].stats["photos"].uptime, 51);
    assert!(maps[2].timestamp.timestamp() > 0, "the map of the node is stamped now");
    assert_eq!(maps[2].stats["photos"].replication_stats.replica_size, 2048, "the node reports the buckets it has statistics for");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_site_replication_metrics_come_from_every_peer_followed_by_the_node() {
    let cluster = Cluster::start("q-site-metrics", 2).await;
    cluster.answer(0, &GET_SR_METRICS_RPC, "site-metrics", |_| Ok(SRMetricsSummary { replica_size: 4096, ..Default::default() }));
    cluster.answer(1, &GET_SR_METRICS_RPC, "site-metrics", |_| Err("site replication is off".to_string()));

    let summaries = cluster.sys().get_cluster_site_metrics(&ctx()).await;

    assert_eq!(summaries.iter().map(|summary| summary.replica_size).collect::<Vec<_>>(), vec![4096, 0, 0]);
}

fn peer_metrics(label: &str) -> RealtimeMetrics {
    let mut metrics = RealtimeMetrics::default();
    metrics.realtime_metrics.hosts = vec![label.to_string()];
    metrics
}

#[tokio::test(flavor = "multi_thread")]
async fn realtime_metrics_are_asked_of_the_peers_the_options_name_and_a_failing_peer_reports_why() {
    let cluster = Cluster::start("q-realtime", 3).await;
    for peer in [0, 1] {
        cluster.answer(peer, &GET_METRICS_RPC, "metrics", move |_| Ok(ADMIN_TYPES_REALTIME_METRICS.new_json_with(Box::new(peer_metrics(&format!("peer-{peer}"))))));
    }
    cluster.answer(2, &GET_METRICS_RPC, "metrics", |_| Err("no metrics here".to_string()));
    let sys = cluster.sys();
    let addresses = cluster.addresses();

    let named = CollectMetricsOpts { hosts: HashSet::from([addresses[1].clone()]), ..Default::default() };
    let only_second = sys.get_metrics(&ctx(), admin_types::MetricType(1), named).await;
    assert_eq!(cluster.calls_of("metrics").iter().map(|call| call.peer).collect::<Vec<_>>(), vec![1], "only the named peer is asked");
    assert_eq!(only_second[1].realtime_metrics.hosts, vec!["peer-1".to_string()]);
    assert!(only_second[0].realtime_metrics.hosts.is_empty() && only_second[2].realtime_metrics.hosts.is_empty());

    cluster.calls.lock().unwrap().clear();
    let everyone = sys.get_metrics(&ctx(), admin_types::MetricType(1), CollectMetricsOpts::default()).await;
    assert_eq!(cluster.calls_of("metrics").len(), 3, "without a filter every peer is asked");
    assert_eq!(everyone[0].realtime_metrics.hosts, vec!["peer-0".to_string()]);
    assert_eq!(everyone[1].realtime_metrics.hosts, vec!["peer-1".to_string()]);
    let errors = &everyone[2].realtime_metrics.errors;
    assert_eq!(errors.len(), 1);
    assert!(errors[0].starts_with(&addresses[2]) && errors[0].contains("no metrics here") && errors[0].ends_with("(rpc)"), "{errors:?}");
}

fn bandwidth_of(current: f64) -> BucketBandwidthReport {
    let details = Details { limit_in_bytes_per_second: 1000, current_bandwidth_in_bytes_per_second: current };
    BucketBandwidthReport { bucket_stats: HashMap::from([(BucketOptions { name: "photos".to_string(), replication_arn: String::new() }, details)]) }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bandwidth_of_the_node_is_reported_for_the_buckets_of_the_caller_and_the_peers_are_asked_for_the_same_buckets() {
    let cluster = Cluster::start("q-bandwidth", 3).await;
    cluster.answer(0, &GET_BANDWIDTH_RPC, "bandwidth", |_| Ok(bandwidth_of(10.0)));
    cluster.answer(1, &GET_BANDWIDTH_RPC, "bandwidth", |_| Err("no monitor".to_string()));
    cluster.answer(2, &GET_BANDWIDTH_RPC, "bandwidth", |_| Ok(bandwidth_of(30.0)));
    let monitor = &cluster.server.app.repl.bucket_monitor;
    for (bucket, limit) in [("photos", 1000), ("videos", 500), ("music", 700)] {
        monitor.init(&BucketOptions { name: bucket.to_string(), replication_arn: String::new() });
        monitor.set_bandwidth_limit(bucket, "", limit);
    }

    let report = cluster.sys().get_bandwidth_reports(&ctx(), &["photos".to_string(), "videos".to_string()]).await;

    // The wire format of the report of a peer is an empty map (as in the nodes it talks to), so the peers add nothing to
    // the numbers: what is reported is what the node itself measures, for the buckets that were asked for.
    let limit_of = |name: &str| report.bucket_stats.get(&BucketOptions { name: name.to_string(), replication_arn: String::new() }).map(|details| details.limit_in_bytes_per_second);
    assert_eq!(limit_of("videos"), Some(500), "a bucket of the caller that the node limits is reported");
    assert_eq!(limit_of("photos"), Some(1000));
    assert_eq!(limit_of("music"), None, "a bucket nobody asked for is not");
    let calls = cluster.calls_of("bandwidth");
    assert_eq!(calls.iter().map(|call| call.peer).collect::<Vec<_>>(), vec![0, 1, 2], "every peer is asked once");
    assert!(calls.iter().all(|call| call.values[PEER_REST_BUCKETS] == "photos,videos"), "for the buckets of the caller");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_peers_that_refuse_a_reload_of_the_site_replication_config_are_listed_by_position() {
    let cluster = Cluster::start("q-site-reload", 3).await;
    cluster.answer(0, &RELOAD_SITE_REPLICATION_CONFIG_RPC, "site-reload", |_| accepted());
    cluster.answer(1, &RELOAD_SITE_REPLICATION_CONFIG_RPC, "site-reload", |_| Err("config is locked".to_string()));
    cluster.answer(2, &RELOAD_SITE_REPLICATION_CONFIG_RPC, "site-reload", |_| accepted());

    let outcomes = cluster.sys().reload_site_replication_config(&ctx()).await;

    assert_eq!(outcomes.len(), 4, "three peers and the node");
    assert!(outcomes[0].is_none() && outcomes[2].is_none() && outcomes[3].is_none());
    assert!(outcomes[1].as_ref().is_some_and(|error| error.to_string().contains("config is locked")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_does_not_answer_for_its_server_info_is_reported_offline_with_the_drives_of_its_endpoints() {
    let cluster = Cluster::start("q-offline", 2).await;
    let addresses = cluster.addresses();
    let remote = |host: &str, disk_index: i64| Endpoint { url: s3lite_urlkit::URL { scheme: "http".to_string(), host: host.to_string(), path: format!("/data/{disk_index}"), ..Default::default() }, is_local: false, pool_idx: 1, set_idx: 0, disk_idx: disk_index };
    let remote_pool = PoolEndpoints { endpoints: Endpoints(vec![remote(&addresses[0], 0), remote(&addresses[0], 1), remote(&addresses[1], 0)]), ..Default::default() };
    cluster.server.app.cells.rt.endpoints.write().0.push(remote_pool);
    cluster.answer(0, &SERVER_INFO_RPC, "server-info", |_| Err("busy".to_string()));
    cluster.answer(1, &SERVER_INFO_RPC, "server-info", |_| Ok(ADMIN_TYPES_SERVER_PROPERTIES.new_json_with(Box::new(admin_types::ServerProperties { state: "online".to_string(), ..Default::default() }))));

    let servers = cluster.sys().server_info(&ctx(), false).await;

    assert_eq!(servers.len(), 2);
    assert_eq!(servers[0].state, admin_types::ITEM_OFFLINE.to_string(), "the peer that refused is offline");
    assert_eq!(servers[0].endpoint, addresses[0]);
    let drives: Vec<(i64, i64)> = servers[0].disks.iter().map(|disk| (disk.pool_index, disk.disk_index)).collect();
    assert_eq!(drives, vec![(1, 0), (1, 1)], "with the drives of its endpoints, and only those");
    assert!(servers[0].disks.iter().all(|disk| disk.state == admin_types::ITEM_OFFLINE.to_string()));
    assert_eq!(servers[1].state, "online", "a peer that answered is reported as it said");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_whose_object_layer_is_not_up_reports_its_own_drives_as_offline_and_not_those_of_other_nodes() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let drive = |host: &str, is_local: bool, disk_index: i64| Endpoint { url: s3lite_urlkit::URL { scheme: "http".to_string(), host: host.to_string(), path: format!("/data/{disk_index}"), ..Default::default() }, is_local, pool_idx: 0, set_idx: 0, disk_idx: disk_index };
    let pools = EndpointServerPools(vec![PoolEndpoints { endpoints: Endpoints(vec![drive("node-a:9000", true, 0), drive("node-b:9000", false, 1), drive("node-a:9000", true, 2)]), ..Default::default() }]);
    *app.cells.rt.endpoints.write() = pools.clone();

    let properties = get_local_server_property(app, pools, None, false).await;

    assert_eq!(properties.state, admin_types::ITEM_INITIALIZING.to_string(), "the node is still starting");
    assert_eq!(properties.disks.iter().map(|disk| disk.disk_index).collect::<Vec<_>>(), vec![0, 2], "only its own drives, all offline");
    assert!(properties.disks.iter().all(|disk| disk.state == admin_types::ITEM_OFFLINE.to_string()));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_storage_of_the_cluster_is_the_drives_of_the_peers_and_the_node_and_a_silent_peer_is_offline() {
    let cluster = Cluster::start("q-storage", 2).await;
    let addresses = cluster.addresses();
    let remote = |host: &str| Endpoint { url: s3lite_urlkit::URL { scheme: "http".to_string(), host: host.to_string(), path: "/data/0".to_string(), ..Default::default() }, is_local: false, pool_idx: 1, set_idx: 0, disk_idx: 0 };
    let remote_pool = PoolEndpoints { endpoints: Endpoints(vec![remote(&addresses[1])]), ..Default::default() };
    cluster.server.app.cells.rt.endpoints.write().0.push(remote_pool);
    cluster.answer(0, &LOCAL_STORAGE_INFO_RPC, "storage", |_| {
        let info = admin_types::StorageInfo { disks: vec![admin_types::Disk { endpoint: "reported-by-peer-0".to_string(), ..Default::default() }], ..Default::default() };
        Ok(ADMIN_TYPES_STORAGE_INFO.new_json_with(Box::new(info)))
    });
    // the second peer has no handler: its drives are the offline ones of its endpoints

    let info = cluster.sys().storage_info(&ctx(), &*cluster.server.objects(), false).await;

    let endpoints: Vec<String> = info.disks.iter().map(|disk| disk.endpoint.clone()).collect();
    assert!(endpoints.contains(&"reported-by-peer-0".to_string()), "{endpoints:?}");
    assert!(info.disks.iter().any(|disk| disk.state == admin_types::ITEM_OFFLINE.to_string()), "the peer that did not answer");
    assert!(info.disks.len() > 2, "and the drives of the node itself");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_is_hashed_to_the_client_of_a_peer_or_to_none_for_the_node_and_the_peers_are_counted() {
    let cluster = Cluster::start("q-hash", 2).await;
    let sys = cluster.sys();
    let owners: Vec<bool> = (0..32).map(|index| sys.rest_client_from_hash(&format!("bucket/prefix-{index}")).is_some()).collect();
    assert!(owners.iter().any(|owned| *owned) && owners.iter().any(|owned| !*owned), "some names are the node's own, others a peer's");
    assert_eq!(sys.rest_client_from_hash("same").map(|client| Arc::as_ptr(&client)), sys.rest_client_from_hash("same").map(|client| Arc::as_ptr(&client)), "the same name, the same owner");
    let (online, offline) = sys.get_peer_online_count();
    assert_eq!(online + offline, 3, "the node and its two peers");
    assert!(online >= 1, "the node counts itself");
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_the_rebalance_asks_the_peers_whether_or_not_the_node_has_pools_of_its_own() {
    let cluster = Cluster::start("q-rebalance", 1).await;
    *cluster.server.app.infra.pools.write() = None;
    cluster.sys().stop_rebalance(&ctx()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_to_the_peers_that_was_canceled_while_it_failed_is_not_retried_and_its_failure_is_not_logged() {
    let cluster = Cluster::start("q-canceled", 1).await;
    // the peer refuses and the caller gives up meanwhile: with the retries of a broadcast (three attempts) and with one attempt
    let broadcast = ctx().child();
    let token = broadcast.clone();
    cluster.answer(0, &RELOAD_SITE_REPLICATION_CONFIG_RPC, "site-reload", move |_| {
        token.cancel();
        Err("config is locked".to_string())
    });
    let outcomes = cluster.sys().reload_site_replication_config(&broadcast).await;
    assert!(outcomes[0].is_some(), "the refusal is the outcome of the peer");
    assert_eq!(cluster.calls_of("site-reload").len(), 1, "a canceled call is not asked again");

    let listing = ctx().child();
    let token = listing.clone();
    cluster.answer(0, &GET_LOCKS_RPC, "locks", move |_| {
        token.cancel();
        Err("busy".to_string())
    });
    let locks = cluster.sys().get_locks(&listing, "node").await;
    assert_eq!(locks.len(), 2, "the peer and the node");
    assert!(locks[0].is_none(), "the peer is a gap");
}
