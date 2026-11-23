//! The calls of a peer over the grid and HTTP of a node, with the clients of the product: every call travels the wire and
//! meets the handler the boot registered for it.
use super::internode_rig::Rig;
use crate::admin_types;
use crate::cmd::bucket;
use crate::cmd::rest_kit::trace::named;
use s3lite_config::internal::config::drive;
use s3lite_metacache::cmd::console;
use s3lite_metacache::cmd::metacache::Metacache;
use s3lite_metacache::cmd::metacache_set::ListPathOptions;
use s3lite_ports::cmd::iam_cache::IamMappingLoader;
use s3lite_ports::hubs::iam::{
    IamGroupReload, IamPeerReload, PolicyAdministration, ServiceAccountAdministration,
    UserAdministration,
};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_client::cmd::peer_rest_client::{
    DELETE_BUCKET_RPC, HEAD_BUCKET_RPC, HEAL_BUCKET_RPC, LIST_BUCKETS_RPC, MAKE_BUCKET_RPC,
    PeerRESTClient, RESTORE_CAPABILITY_RPC, SIGNAL_SERVICE_RPC, as_requester, new_peer_rest_client,
};
use s3lite_rpc_proto::cmd::PEER_REST_SIGNAL;
use s3lite_rpc_proto::cmd::peer_s3_common::PEER_S3_BUCKET;
use s3lite_services::cmd::{
    BucketMetadataBroadcast, ClusterDiagnostics, ClusterHardwareInfo, ClusterMetricStreams,
    ClusterStorageInfo, ClusterSystemInfo, DataUsageCacheIO, GET_LAST_DAY_TIER_STATS_RPC,
    GET_LOCKS_RPC, GET_METACACHE_LISTING_RPC, GET_METRICS_RPC, GET_PEER_BUCKET_METRICS_RPC,
    GET_PEER_METRICS_RPC, GET_RESOURCE_METRICS_RPC, GET_SR_METRICS_RPC, IamAccountPeerBroadcast,
    IamPeerBroadcast, LifecycleSysHandle, NotificationRules, PoolDecommissionControl,
    PoolRebalanceControl, PoolTopologyBroadcast, ServiceControlBroadcast, ServiceSignal,
    SiteReplicationStartup, UPDATE_METACACHE_LISTING_RPC, host, metrics,
};
use s3lite_types::cmd::bucket_options::BucketOptions;
use s3lite_xl_storage::host::XlStorageHost;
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
use crate::internal::grid;
use crate::pkg::net as xnet;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

fn peer_client(rig: &Rig) -> Arc<PeerRESTClient> {
    let host: xnet::Host = xnet::parse_host(rig.address()).expect("the host of the node");
    Arc::new(new_peer_rest_client(&host, &rig.grid_host, rig.rpc_host()))
}

fn ctx() -> grid::Ctx {
    grid::Ctx::background()
}

fn requester(rig: &Rig) -> Option<Arc<grid::Connection>> {
    Some(rig.connection())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_information_a_peer_asks_for_is_answered_over_the_grid() {
    let rig = Rig::start("internode-info").await;
    let client = peer_client(&rig);
    assert_eq!(client.local_storage_info(&ctx(), false).await.expect("storage info").disks.len(), 4);
    client.server_info(&ctx(), false).await.expect("server info");
    client.get_cp_us(&ctx()).await.expect("cpus");
    client.get_net_info(&ctx()).await.expect("network");
    client.get_partitions(&ctx()).await.expect("partitions");
    client.get_os_info(&ctx()).await.expect("os");
    client.get_se_linux_info(&ctx()).await.expect("services");
    client.get_sys_config(&ctx()).await.expect("system config");
    client.get_sys_errors(&ctx()).await.expect("system errors");
    client.get_mem_info(&ctx()).await.expect("memory");
    client.get_proc_info(&ctx()).await.expect("process");
    client.background_heal_status(&ctx()).await.expect("heal status");
    assert!(client.get_all_bucket_stats(&ctx()).await.expect("all stats").stats.is_empty());
    client.get_bucket_stats(&ctx(), "photos").await.expect("stats of a bucket");
    assert!(client.monitor_bandwidth(&ctx(), vec!["photos".to_string()]).await.expect("bandwidth").bucket_stats.is_empty());
    let connection = requester(&rig);
    let locks = GET_LOCKS_RPC.call(ctx(), as_requester(&connection), grid::new_mss()).await.expect("locks");
    assert!(locks.is_empty());
    GET_METRICS_RPC.call(ctx(), as_requester(&connection), grid::URLValues::default()).await.expect("metrics");
    GET_SR_METRICS_RPC.call(ctx(), as_requester(&connection), grid::new_mss()).await.expect("site replication metrics");
    GET_LAST_DAY_TIER_STATS_RPC.call(ctx(), as_requester(&connection), grid::new_mss()).await.expect("tier statistics");
    for metrics in [&GET_RESOURCE_METRICS_RPC, &GET_PEER_METRICS_RPC, &GET_PEER_BUCKET_METRICS_RPC] {
        metrics.call(ctx(), as_requester(&connection), grid::new_mss()).await.expect("metric groups");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_iam_and_bucket_notifications_of_a_peer_reach_the_node() {
    let rig = Rig::start("internode-notify").await;
    let client = peer_client(&rig);
    rig.node.make_bucket("photos").await;
    assert_eq!(rig.node.put("/api/v1/users/alice", r#"{"secretKey":"alice-secret-123","status":"enabled"}"#).await.status, 200);
    assert_eq!(rig.node.put("/api/v1/groups/devs/members", r#"{"members":["alice"]}"#).await.status, 200);
    client.load_user_by_access_key(&ctx(), "alice", false).await.expect("load user");
    client.load_group(&ctx(), "devs").await.expect("load group");
    client.load_policy(&ctx(), "readonly").await.expect("load policy");
    client.load_policy_mapping(&ctx(), "devs", 0, true).await.expect("load mapping");
    client.load_service_account(&ctx(), "alicekey01").await.expect("load service account");
    client.delete_service_account(&ctx(), "alicekey01").await.expect("delete service account");
    client.delete_policy(&ctx(), "readonly").await.expect("delete policy");
    client.delete_user(&ctx(), "nobody").await.expect("delete user");
    client.load_bucket_metadata(&ctx(), "photos").await.expect("load bucket metadata");
    client.delete_bucket_metadata(&ctx(), "photos").await.expect("delete bucket metadata");
    client.reload_site_replication_config(&ctx()).await.expect("site replication");
    client.reload_pool_meta(&ctx()).await.expect("pool metadata");
    client.delete_upload_id(&ctx(), "upload-1").await.expect("upload id");
    client.stop_rebalance(&ctx()).await.expect("stop rebalance");
    client.load_rebalance_meta(&ctx(), false).await.expect("rebalance metadata");
    client.load_transition_tier_config(&ctx()).await.expect("tier config");
    let connection = requester(&rig);
    let signal = |signal: ServiceSignal| grid::new_mss_with(std::collections::HashMap::from([(PEER_REST_SIGNAL.to_string(), (signal as i64).to_string())]));
    SIGNAL_SERVICE_RPC.call(ctx(), as_requester(&connection), signal(ServiceFreeze)).await.expect("freeze");
    assert_eq!(rig.node.app.life.service_freeze_cnt.load(std::sync::atomic::Ordering::SeqCst), 1);
    SIGNAL_SERVICE_RPC.call(ctx(), as_requester(&connection), signal(ServiceUnFreeze)).await.expect("unfreeze");
    assert_eq!(rig.node.app.life.service_freeze_cnt.load(std::sync::atomic::Ordering::SeqCst), 0);
    let refused = client.load_group(&ctx(), "").await.expect_err("a group is named");
    assert!(refused.to_string().contains("group is missing"), "{refused}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_buckets_of_the_drives_are_made_listed_healed_and_deleted_for_a_peer() {
    let rig = Rig::start("internode-buckets").await;
    let connection = requester(&rig);
    let named = |bucket: &str| grid::new_mss_with(std::collections::HashMap::from([(PEER_S3_BUCKET.to_string(), bucket.to_string())]));
    MAKE_BUCKET_RPC.call(ctx(), as_requester(&connection), named("photos")).await.expect("make");
    assert_eq!(HEAD_BUCKET_RPC.call(ctx(), as_requester(&connection), named("photos")).await.expect("head").name, "photos");
    let listed = LIST_BUCKETS_RPC.call(ctx(), as_requester(&connection), BucketOptions::default()).await.expect("list");
    assert_eq!(listed.val.as_ref().map(Vec::len), Some(1));
    HEAL_BUCKET_RPC.call(ctx(), as_requester(&connection), named("photos")).await.expect("heal");
    DELETE_BUCKET_RPC.call(ctx(), as_requester(&connection), named("photos")).await.expect("delete");
    let missing = HEAD_BUCKET_RPC.call(ctx(), as_requester(&connection), named("photos")).await.expect_err("a deleted bucket is gone");
    assert!(!missing.to_string().is_empty());
    let options = ListPathOptions { id: "listing".to_string(), bucket: "photos".to_string(), create: true, base_dir: "dir/".to_string(), ..Default::default() };
    GET_METACACHE_LISTING_RPC.call(ctx(), as_requester(&connection), options).await.expect("a listing");
    let unknown = Metacache { id: "never".to_string(), bucket: "photos".to_string(), ..Default::default() };
    assert!(UPDATE_METACACHE_LISTING_RPC.call(ctx(), as_requester(&connection), unknown).await.is_err());
    RESTORE_CAPABILITY_RPC.call(ctx(), as_requester(&connection), grid::new_mss()).await.expect("capabilities");
}

/// Reads the stream until a frame holds the text: the node may send others (history of the log, its own calls) before it.
async fn next_containing(frames: &mut mpsc::Receiver<Vec<u8>>, text: &str) -> bool {
    while let Ok(Some(frame)) = tokio::time::timeout(Duration::from_secs(10), frames.recv()).await {
        if String::from_utf8_lossy(&frame).contains(text) {
            return true;
        }
    }
    false
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_follows_the_trace_and_the_console_log_of_the_node() {
    let rig = Rig::start("internode-streams").await;
    let client = peer_client(&rig);
    let peer_ctx = ctx().child();
    let (trace_out, mut traces) = mpsc::channel(16);
    client.trace(peer_ctx.clone(), trace_out, admin_types::ServiceTraceOpts { s3: true, ..Default::default() });
    let (log_out, mut lines) = mpsc::channel(16);
    client.console_log(peer_ctx.clone(), admin_types::LOG_MASK_ALL, log_out);
    let console = rig.node.app.tele.console_sys.read().clone().expect("the console logger");
    for _ in 0..200 {
        if rig.node.app.tele.trace.subscribers() > 0 && console.pubsub.subscribers() > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    rig.node.app.tele.trace.publish(admin_types::TraceInfo { trace_type: admin_types::TRACE_S3, func_name: "s3.GetObject".to_string(), ..Default::default() });
    let entry = admin_types::logger::log::Entry { level: "ERROR".to_string(), message: "disk failed".to_string(), time: s3lite_time::Timestamp::now(), ..Default::default() };
    let _ = console.deliver_entry(&s3lite_ctx::Ctx::background(), &entry).await;
    assert!(next_containing(&mut traces, "s3.GetObject").await, "the trace event arrives");
    assert!(next_containing(&mut lines, "disk failed").await, "the log line arrives");
    peer_ctx.cancel();
    for _ in 0..200 {
        if rig.node.app.tele.trace.subscribers() == 0 && console.pubsub.subscribers() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_reaches_the_http_calls_of_the_node() {
    let rig = Rig::start("internode-http").await;
    let client = peer_client(&rig);
    let report = client.netperf(&ctx(), Duration::from_secs(1)).await.expect("network speed");
    assert!(report.error.is_empty(), "{}", report.error);
    let drive = client.drive_speed_test(&ctx(), admin_types::DriveSpeedTestOpts { serial: true, block_size: 4096, file_size: 65536, ..Default::default() }).await.expect("drive speed");
    assert!(!drive.endpoint.is_empty());
    let mut entries = client.get_replication_mrf(&ctx(), "photos").await.expect("the backlog");
    assert!(entries.recv().await.is_none(), "nothing waits for replication");
}
