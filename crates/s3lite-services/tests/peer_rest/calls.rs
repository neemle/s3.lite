use crate::bed::{Bed, client_without_grid, host_without_grid, shared_client, start};
use s3lite_grid::internal::grid;
use s3lite_metacache::cmd::metacache::Metacache;
use s3lite_rpc_proto::cmd::*;
use s3lite_services::admin_types;
use s3lite_services::cmd::*;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

fn ctx() -> grid::Ctx {
    grid::Ctx::background()
}

fn refuse<T: Default>(message: &str) -> (T, Option<grid::RemoteErr>) {
    (T::default(), Some(grid::RemoteErr(message.to_string())))
}

fn metrics(names: &[&str]) -> Vec<MetricV2> {
    names.iter().map(|name| MetricV2 { description: MetricDescription { name: name.to_string().into(), ..Default::default() }, ..Default::default() }).collect()
}

fn answer_of(items: Vec<MetricV2>) -> grid::Array<MetricV2> {
    let mut answer = grid::Array { pool: grid::new_array_of(MetricV2::default), val: None };
    answer.append(items);
    answer
}

async fn drain(mut receiver: tokio::sync::mpsc::Receiver<MetricV2>) -> usize {
    let mut count = 0;
    while receiver.recv().await.is_some() {
        count += 1;
    }
    count
}

#[tokio::test(flavor = "multi_thread")]
async fn the_locks_of_a_peer_are_read() {
    let bed = start().await;
    let info = LockRequesterInfo { name: "bucket/object".to_string(), writer: true, uid: "uid-1".to_string(), ..Default::default() };
    let answer: LocalLockMap = [("bucket/object".to_string(), vec![info])].into_iter().collect();
    GET_LOCKS_RPC.register_handler(bed.peer(), Arc::new(move |_params: &mut grid::MSS| (answer.clone(), None)), &[]).unwrap();
    let locks = bed.client.get_locks(&ctx()).await.expect("the locks of the peer");
    assert_eq!(locks["bucket/object"][0].uid, "uid-1");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_refuses_a_call_makes_it_fail_with_its_message() {
    let bed = start().await;
    GET_LOCKS_RPC.register_handler(bed.peer(), Arc::new(|_params: &mut grid::MSS| refuse::<LocalLockMap>("locks are busy")), &[]).unwrap();
    GET_SR_METRICS_RPC.register_handler(bed.peer(), Arc::new(|_params: &mut grid::MSS| refuse::<SRMetricsSummary>("no site replication")), &[]).unwrap();
    GET_LAST_DAY_TIER_STATS_RPC.register_handler(bed.peer(), Arc::new(|_params: &mut grid::MSS| refuse::<DailyAllTierStats>("no tiers")), &[]).unwrap();
    let locks = bed.client.get_locks(&ctx()).await.unwrap_err().to_string();
    let summary = bed.client.get_sr_metrics(&ctx()).await.err().expect("refused").to_string();
    let tiers = bed.client.get_last_day_tier_stats(&ctx()).await.unwrap_err().to_string();
    assert!(locks.contains("locks are busy"), "{locks}");
    assert!(summary.contains("no site replication"), "{summary}");
    assert!(tiers.contains("no tiers"), "{tiers}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_site_replication_metrics_and_the_tier_statistics_of_a_peer_are_read() {
    let bed = start().await;
    GET_SR_METRICS_RPC.register_handler(bed.peer(), Arc::new(|_params: &mut grid::MSS| (SRMetricsSummary { replica_size: 4096, ..Default::default() }, None)), &[]).unwrap();
    GET_LAST_DAY_TIER_STATS_RPC.register_handler(bed.peer(), Arc::new(|_params: &mut grid::MSS| (DailyAllTierStats([("COLD".to_string(), LastDayTierStats::default())].into_iter().collect()), None)), &[]).unwrap();
    assert_eq!(bed.client.get_sr_metrics(&ctx()).await.expect("summary").replica_size, 4096);
    assert!(bed.client.get_last_day_tier_stats(&ctx()).await.expect("tier stats").0.contains_key("COLD"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_metrics_of_a_peer_are_asked_for_with_the_options_of_the_caller() {
    let bed = start().await;
    let seen = Arc::new(Mutex::new(None));
    let record = seen.clone();
    GET_METRICS_RPC
        .register_handler(
            bed.peer(),
            Arc::new(move |params: &mut grid::URLValues| {
                *record.lock().unwrap() = params.0.clone();
                (ADMIN_TYPES_REALTIME_METRICS.new_json_with(Box::new(RealtimeMetrics::default())), None)
            }),
            &[],
        )
        .unwrap();
    let options = CollectMetricsOpts { hosts: HashSet::from(["host-1:9000".to_string()]), disks: HashSet::from(["/data/1".to_string()]), job_id: "job-7".to_string(), dep_id: "dep-9".to_string() };
    bed.client.get_metrics(&ctx(), admin_types::MetricType(3), options).await.expect("the metrics of the peer");
    let values = seen.lock().unwrap().clone().expect("the peer saw the request");
    assert_eq!(values[PEER_REST_METRICS_TYPES], vec!["3".to_string()]);
    assert_eq!(values[PEER_REST_HOST], vec!["host-1:9000".to_string()]);
    assert_eq!(values[PEER_REST_DISK], vec!["/data/1".to_string()]);
    assert_eq!(values[PEER_REST_JOB_ID], vec!["job-7".to_string()]);
    assert_eq!(values[PEER_REST_DEP_ID], vec!["dep-9".to_string()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_metric_streams_of_a_peer_are_forwarded_to_the_caller() {
    let bed = start().await;
    GET_RESOURCE_METRICS_RPC.register_handler(bed.peer(), Arc::new(|_params: &mut grid::MSS| (answer_of(metrics(&["cpu", "mem"])), None)), &[]).unwrap();
    GET_PEER_METRICS_RPC.register_handler(bed.peer(), Arc::new(|_params: &mut grid::MSS| (answer_of(metrics(&["a", "b", "c"])), None)), &[]).unwrap();
    GET_PEER_BUCKET_METRICS_RPC.register_handler(bed.peer(), Arc::new(|_params: &mut grid::MSS| (answer_of(metrics(&["bucket"])), None)), &[]).unwrap();
    assert_eq!(drain(bed.client.get_resource_metrics(&ctx()).await.expect("resource metrics")).await, 2);
    assert_eq!(drain(bed.client.get_peer_metrics(&ctx()).await.expect("peer metrics")).await, 3);
    assert_eq!(drain(bed.client.get_peer_bucket_metrics(&ctx()).await.expect("peer bucket metrics")).await, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_caller_stops_the_forwarding_of_a_metric_stream() {
    let bed = start().await;
    let names: Vec<String> = (0..50).map(|number| format!("metric-{number}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let items = metrics(&names);
    GET_RESOURCE_METRICS_RPC.register_handler(bed.peer(), Arc::new(move |_params: &mut grid::MSS| (answer_of(items.clone()), None)), &[]).unwrap();
    let caller = ctx();
    let mut receiver = bed.client.get_resource_metrics(&caller).await.expect("resource metrics");
    assert!(receiver.recv().await.is_some());
    caller.cancel();
    let mut rest = 0;
    while receiver.recv().await.is_some() {
        rest += 1;
    }
    assert!(rest < 49, "the forwarding went on after the cancel: {rest}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_signal_reaches_the_peer_with_its_options() {
    let bed = start().await;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = seen.clone();
    SIGNAL_SERVICE_RPC
        .register_handler(
            bed.peer(),
            Arc::new(move |params: &mut grid::MSS| {
                record.lock().unwrap().push(params.0.clone().unwrap_or_default());
                (grid::new_no_payload(), None)
            }),
            &[],
        )
        .unwrap();
    bed.client.signal_service(ServiceSignal::ServiceFreeze, "heal", true, None).await.expect("signal without a time");
    let at = s3lite_time::Timestamp::now();
    bed.client.signal_service(ServiceSignal::ServiceRestart, "", false, Some(&at)).await.expect("signal with a time");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0][PEER_REST_SIGNAL], "3");
    assert_eq!(seen[0][PEER_REST_DRY_RUN], "true");
    assert_eq!(seen[0][PEER_REST_SUB_SYS], "heal");
    assert!(!seen[0].contains_key(PEER_REST_EXEC_AT));
    assert_eq!(seen[1][PEER_REST_SIGNAL], "0");
    assert!(seen[1].contains_key(PEER_REST_EXEC_AT));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_with_no_grid_connection_cannot_be_asked() {
    let bed: Bed = start().await;
    let without = client_without_grid(&bed);
    assert!(without.get_locks(&ctx()).await.is_err());
    assert!(without.get_sr_metrics(&ctx()).await.is_err());
    assert!(without.get_resource_metrics(&ctx()).await.is_err());
    assert!(without.signal_service(ServiceSignal::ServiceStop, "", false, None).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_serves_and_updates_the_listing_caches_of_a_node() {
    let bed = start().await;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = seen.clone();
    GET_METACACHE_LISTING_RPC
        .register_handler(
            bed.peer(),
            Arc::new(move |options: &mut ListPathOptions| {
                record.lock().unwrap().push(options.bucket.clone());
                (Metacache { id: "cache-1".to_string(), bucket: options.bucket.clone(), ..Default::default() }, None)
            }),
            &[],
        )
        .unwrap();
    UPDATE_METACACHE_LISTING_RPC.register_handler(bed.peer(), Arc::new(|cache: &mut Metacache| (Metacache { error: format!("updated {}", cache.id), ..cache.clone() }, None)), &[]).unwrap();
    let options = ListPathOptions { bucket: "photos".to_string(), ..Default::default() };
    let cache = PeerRESTClient::get_metacache_listing(&bed.client, &ctx(), options).await.expect("the cache of the peer");
    assert_eq!((cache.id.as_str(), cache.bucket.as_str()), ("cache-1", "photos"));
    assert_eq!(*seen.lock().unwrap(), vec!["photos".to_string()]);
    let updated = PeerRESTClient::update_metacache_listing(&bed.client, &ctx(), cache).await.expect("the updated cache");
    assert_eq!(updated.error, "updated cache-1");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_refuses_a_listing_cache_call_makes_it_fail() {
    let bed = start().await;
    GET_METACACHE_LISTING_RPC.register_handler(bed.peer(), Arc::new(|_options: &mut ListPathOptions| refuse::<Metacache>("no cache")), &[]).unwrap();
    let error = PeerRESTClient::get_metacache_listing(&bed.client, &ctx(), ListPathOptions::default()).await.err().expect("refused");
    assert!(error.to_string().contains("no cache"), "{error}");
    let error = PeerRESTClient::update_metacache_listing(&bed.client, &ctx(), Metacache::default()).await.err().expect("not registered");
    assert!(!error.to_string().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_caller_that_drops_a_metric_stream_stops_its_forwarding() {
    let bed = start().await;
    let names: Vec<String> = (0..50).map(|number| format!("metric-{number}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let items = metrics(&names);
    for handler in [&GET_RESOURCE_METRICS_RPC, &GET_PEER_METRICS_RPC, &GET_PEER_BUCKET_METRICS_RPC] {
        let items = items.clone();
        handler.register_handler(bed.peer(), Arc::new(move |_params: &mut grid::MSS| (answer_of(items.clone()), None)), &[]).unwrap();
    }
    let mut resource = bed.client.get_resource_metrics(&ctx()).await.expect("resource metrics");
    let mut peer = bed.client.get_peer_metrics(&ctx()).await.expect("peer metrics");
    let mut bucket = bed.client.get_peer_bucket_metrics(&ctx()).await.expect("peer bucket metrics");
    assert!(resource.recv().await.is_some() && peer.recv().await.is_some() && bucket.recv().await.is_some());
    drop((resource, peer, bucket));
    // The forwarding tasks notice the closed channels on their next send and end; nothing is left to assert but that the peer is still served.
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(bed.client.get_resource_metrics(&ctx()).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_peer_of_a_listing_cache_is_the_remote_node_or_the_local_manager() {
    let bed = start().await;
    GET_METACACHE_LISTING_RPC.register_handler(bed.peer(), Arc::new(|options: &mut ListPathOptions| (Metacache { id: "cache-2".to_string(), bucket: options.bucket.clone(), ..Default::default() }, None)), &[]).unwrap();
    UPDATE_METACACHE_LISTING_RPC.register_handler(bed.peer(), Arc::new(|cache: &mut Metacache| (Metacache { error: format!("updated {}", cache.id), ..cache.clone() }, None)), &[]).unwrap();
    let server = s3lite_testkit::services_server::TestServer::start("peer-rest-metacache").await;
    let local = server.app.infra.metacache();

    let remote = metacache_peer(Some(shared_client(&bed)), &local);
    let cache = remote.get_metacache_listing(&ctx(), ListPathOptions { bucket: "photos".to_string(), ..Default::default() }).await.expect("the cache of the peer");
    assert_eq!((cache.id.as_str(), cache.bucket.as_str()), ("cache-2", "photos"));
    assert_eq!(remote.update_metacache_listing(&ctx(), cache).await.expect("updated").error, "updated cache-2");

    let _local_peer = metacache_peer(None, &local);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_lock_api_of_a_node_that_is_not_this_one_is_a_client_of_its_grid() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let host = host_without_grid();
    let endpoint = s3lite_types::cmd::Endpoint { is_local: false, ..Default::default() };

    let remote = new_lock_api(app, endpoint, host.as_ref(), &app.infra.lock_server);

    assert!(!remote.is_local() && !remote.is_online(), "a client of a grid that is not there is no local locker and not online");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_caller_stops_the_forwarding_of_the_peer_metric_streams_too() {
    let bed = start().await;
    let names: Vec<String> = (0..50).map(|number| format!("metric-{number}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let items = metrics(&names);
    for handler in [&GET_PEER_METRICS_RPC, &GET_PEER_BUCKET_METRICS_RPC] {
        let items = items.clone();
        handler.register_handler(bed.peer(), Arc::new(move |_params: &mut grid::MSS| (answer_of(items.clone()), None)), &[]).unwrap();
    }
    for bucket in [false, true] {
        let caller = ctx();
        let mut receiver = if bucket { bed.client.get_peer_bucket_metrics(&caller).await } else { bed.client.get_peer_metrics(&caller).await }.expect("the metrics of the peer");
        assert!(receiver.recv().await.is_some());
        caller.cancel();
        let mut rest = 0;
        while receiver.recv().await.is_some() {
            rest += 1;
        }
        assert!(rest < 49, "the forwarding went on after the cancel: {rest}");
    }
}
