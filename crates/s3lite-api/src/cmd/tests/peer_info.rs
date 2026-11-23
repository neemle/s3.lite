//! The information calls a peer makes on this node: locks, storage, server properties, system information, bucket
//! statistics, tier statistics, metrics and the heal status.
use super::peer_calls::{message, parameters, peer_of, without_object_layer};
use super::server::TestServer;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_rpc_proto::cmd::{
    PEER_REST_BUCKET, PEER_REST_DISK, PEER_REST_HOST, PEER_REST_METRICS, PEER_REST_METRICS_TYPES,
};
use s3lite_services::cmd::{RemoteTargetLocks, new_local_locker};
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
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread")]
async fn the_locks_of_the_node_are_listed() {
    let server = TestServer::start("peer-locks").await;
    let locker = Arc::new(new_local_locker(server.app));
    *server.app.infra.lock_server.write() = Some(locker.clone());
    let args = crate::internal::dsync::LockArgs { uid: "u1".to_string(), resources: vec!["bucket/object".to_string()], owner: "o".to_string(), ..Default::default() };
    assert!(locker.lock_exclusive(Default::default(), args).await.unwrap());
    let (locks, error) = peer_of(server.app).get_locks_handler(&mut grid::new_mss()).await;
    assert!(error.is_none());
    assert_eq!(locks.keys().collect::<Vec<_>>(), ["bucket/object"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_local_storage_info_lists_the_drives_of_the_node() {
    let server = TestServer::start("peer-storage").await;
    let peer = peer_of(server.app);
    let (mut info, error) = peer.local_storage_info_handler(&mut parameters(&[(PEER_REST_METRICS, "true")])).await;
    assert!(error.is_none());
    assert_eq!(info.value().disks.len(), 4);
    let (_, error) = peer.local_storage_info_handler(&mut parameters(&[(PEER_REST_METRICS, "perhaps")])).await;
    assert!(!message(error).is_empty(), "an unreadable flag is an error");
    let (_, error) = without_object_layer().local_storage_info_handler(&mut grid::new_mss()).await;
    assert_eq!(message(error), "Server not initialized, please try again");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_server_properties_name_the_node() {
    let server = TestServer::start("peer-properties").await;
    let peer = peer_of(server.app);
    let (properties, error) = peer.server_info_handler(&mut parameters(&[(PEER_REST_METRICS, "false")])).await;
    assert!(error.is_none() && properties.val.is_some());
    let (_, error) = peer.server_info_handler(&mut parameters(&[(PEER_REST_METRICS, "perhaps")])).await;
    assert!(!message(error).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_system_information_calls_answer_for_the_node() {
    let server = TestServer::start("peer-system").await;
    let peer = peer_of(server.app);
    let mut none = grid::new_mss();
    assert!(peer.get_cp_us_handler(&mut none).await.0.val.is_some());
    assert!(peer.get_net_info_handler(&mut none).await.0.val.is_some());
    assert!(peer.get_partitions_handler(&mut none).await.0.val.is_some());
    assert!(peer.get_os_info_handler(&mut none).await.0.val.is_some());
    assert!(peer.get_proc_info_handler(&mut none).await.0.val.is_some());
    assert!(peer.get_mem_info_handler(&mut none).await.0.val.is_some());
    assert!(peer.get_sys_config_handler(&mut none).await.0.val.is_some());
    assert!(peer.get_sys_services_handler(&mut none).await.0.val.is_some());
    assert!(peer.get_sys_errors_handler(&mut none).await.0.val.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_metrics_a_peer_asks_for_default_to_all_types() {
    let server = TestServer::start("peer-metrics").await;
    let peer = peer_of(server.app);
    let mut values = grid::URLValues::default();
    let (all, error) = peer.get_metrics_handler(&mut values).await;
    assert!(error.is_none() && all.val.is_some());
    let mut some = grid::URLValues(Some(std::collections::HashMap::from([
        (PEER_REST_METRICS_TYPES.to_string(), vec!["1".to_string()]),
        (PEER_REST_DISK.to_string(), vec!["/d1".to_string()]),
        (PEER_REST_HOST.to_string(), vec!["h1".to_string()]),
    ])));
    assert!(peer.get_metrics_handler(&mut some).await.0.val.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_replication_statistics_of_a_bucket_need_its_name() {
    let server = TestServer::start("peer-bucket-stats").await;
    let peer = peer_of(server.app);
    let (_, error) = peer.get_bucket_stats_handler(&mut grid::new_mss()).await;
    assert_eq!(message(error), "Bucket name is missing");
    let (stats, error) = peer.get_bucket_stats_handler(&mut parameters(&[(PEER_REST_BUCKET, "photos")])).await;
    assert!(error.is_none());
    assert!(stats.queue_stats.nodes.len() <= 1);
    let (all, error) = peer.get_all_bucket_stats_handler(&mut grid::new_mss()).await;
    assert!(error.is_none() && all.stats.is_empty());
    let (_, error) = peer.get_sr_metrics_handler(&mut grid::new_mss()).await;
    assert!(error.is_none());
    let (_, error) = without_object_layer().get_sr_metrics_handler(&mut grid::new_mss()).await;
    assert_eq!(message(error), "Server not initialized, please try again");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tier_statistics_need_the_transition_state() {
    let server = TestServer::start("peer-tier-stats").await;
    let (_, error) = peer_of(server.app).get_last_day_tier_stats_handler(&mut grid::new_mss()).await;
    assert!(error.is_none());
    let (_, error) = without_object_layer().get_last_day_tier_stats_handler(&mut grid::new_mss()).await;
    assert_eq!(message(error), "Server not initialized, please try again");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_background_heal_status_needs_the_object_layer() {
    let server = TestServer::start("peer-heal-status").await;
    let (status, error) = peer_of(server.app).background_heal_status_handler(&mut grid::new_mss()).await;
    assert!(error.is_none() && status.val.is_some());
    let (_, error) = without_object_layer().background_heal_status_handler(&mut grid::new_mss()).await;
    assert_eq!(message(error), "Server not initialized, please try again");
}
