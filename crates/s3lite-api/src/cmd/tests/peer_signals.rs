//! The service signals a peer sends (restart, stop, reload, freeze), the calls that reload state and the streams of a peer:
//! what each does on this node and what it answers.
use super::peer_calls::{message, parameters, peer_of, without_object_layer};
use super::scripted_drive::ScriptedDrive;
use super::server::TestServer;
use crate::cmd::bucket;
use crate::cmd::rest_kit::trace::named;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_proto::cmd::{
    PEER_REST_EXEC_AT, PEER_REST_SIGNAL, PEER_REST_START_REBALANCE, PEER_REST_SUB_SYS,
    PEER_REST_UPLOAD_ID, RESTART_UPDATE_DELAY,
};
use s3lite_rpc_proto::cmd::peer_s3_common::PEER_S3_BUCKET;
use s3lite_services::cmd::{DataUsageCacheIO, ServiceSignal, reload};
use s3lite_types::cmd::bucket_options::BucketOptions;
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
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

fn signal(signal: ServiceSignal) -> String {
    (signal as i64).to_string()
}

#[tokio::test]
async fn a_signal_is_named_and_known() {
    let peer = without_object_layer();
    assert_eq!(message(peer.signal_service_handler(&mut grid::new_mss()).await.1), "signal name is missing");
    assert!(!message(peer.signal_service_handler(&mut parameters(&[(PEER_REST_SIGNAL, "restart")])).await.1).is_empty(), "a signal is a number");
    assert_eq!(message(peer.signal_service_handler(&mut parameters(&[(PEER_REST_SIGNAL, "99")])).await.1), "unsupported signal");
}

#[tokio::test]
async fn freezing_and_unfreezing_count_on_the_node() {
    let peer = without_object_layer();
    let freeze = signal(ServiceFreeze);
    assert!(peer.signal_service_handler(&mut parameters(&[(PEER_REST_SIGNAL, freeze.as_str())])).await.1.is_none());
    assert_eq!(peer.app.life.service_freeze_cnt.load(std::sync::atomic::Ordering::SeqCst), 1);
    let unfreeze = signal(ServiceUnFreeze);
    assert!(peer.signal_service_handler(&mut parameters(&[(PEER_REST_SIGNAL, unfreeze.as_str())])).await.1.is_none());
    assert_eq!(peer.app.life.service_freeze_cnt.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_restart_reaches_the_process_unless_it_is_a_dry_run_or_drives_hang() {
    let peer = without_object_layer();
    let restart = signal(ServiceRestart);
    let mut dry = parameters(&[(PEER_REST_SIGNAL, restart.as_str()), ("dry-run", "true")]);
    assert!(peer.signal_service_handler(&mut dry).await.1.is_none());
    let nothing = tokio::time::timeout(Duration::from_millis(50), peer.app.life.service_signal_ch.recv()).await;
    assert!(nothing.is_err(), "a dry run sends nothing to the process");

    assert!(peer.signal_service_handler(&mut parameters(&[(PEER_REST_SIGNAL, restart.as_str())])).await.1.is_none());
    assert_eq!(peer.app.life.service_signal_ch.recv().await, Some(ServiceRestart));
    let stop = signal(ServiceStop);
    assert!(peer.signal_service_handler(&mut parameters(&[(PEER_REST_SIGNAL, stop.as_str())])).await.1.is_none());
    assert_eq!(peer.app.life.service_signal_ch.recv().await, Some(ServiceStop));

    let hung: HashMap<String, Arc<dyn StorageAPI>> = HashMap::from([("/mnt/hung".to_string(), Arc::new(ScriptedDrive::faulty("/mnt/hung", 2)) as Arc<dyn StorageAPI>)]);
    peer.app.infra.drives.replace_map(hung);
    let refused = message(peer.signal_service_handler(&mut parameters(&[(PEER_REST_SIGNAL, restart.as_str())])).await.1);
    assert_eq!(serde_json::from_str::<serde_json::Value>(&refused).unwrap()["/mnt/hung"]["totalWaiting"], 2, "{refused}");
}

#[tokio::test(start_paused = true)]
async fn a_signal_waits_for_the_time_it_names() {
    let peer = without_object_layer();
    let freeze = signal(ServiceFreeze);
    let at = (chrono::Utc::now() + chrono::Duration::seconds(30)).to_rfc3339();
    let started = tokio::time::Instant::now();
    assert!(peer.signal_service_handler(&mut parameters(&[(PEER_REST_SIGNAL, freeze.as_str()), (PEER_REST_EXEC_AT, at.as_str())])).await.1.is_none());
    assert!(started.elapsed() >= Duration::from_secs(29), "{:?}", started.elapsed());

    let started = tokio::time::Instant::now();
    assert!(peer.signal_service_handler(&mut parameters(&[(PEER_REST_SIGNAL, freeze.as_str()), (PEER_REST_EXEC_AT, "not a time")])).await.1.is_none());
    assert!(started.elapsed() >= RESTART_UPDATE_DELAY, "a time that cannot be read waits the restart delay: {:?}", started.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dynamic_config_reload_needs_the_object_layer() {
    let reload = signal(ServiceReloadDynamic);
    let reload_params = |sub_sys: &str| parameters(&[(PEER_REST_SIGNAL, reload.as_str()), (PEER_REST_SUB_SYS, sub_sys)]);
    assert_eq!(message(without_object_layer().signal_service_handler(&mut reload_params("")).await.1), "Server not initialized, please try again");
    let server = TestServer::start("peer-reload").await;
    let peer = peer_of(server.app);
    assert!(peer.signal_service_handler(&mut reload_params("")).await.1.is_none());
    assert!(peer.signal_service_handler(&mut reload_params("api")).await.1.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn state_reloads_need_the_object_layer_and_a_pooled_setup() {
    let missing = without_object_layer();
    let mut none = grid::new_mss();
    for error in [
        missing.reload_site_replication_config_handler(&mut none).await.1,
        missing.reload_pool_meta_handler(&mut none).await.1,
        missing.handler_clear_upload_id(&mut none).await.1,
        missing.stop_rebalance_handler(&mut none).await.1,
        missing.load_rebalance_meta_handler(&mut none).await.1,
        missing.load_transition_tier_config_handler(&mut none).await.1,
    ] {
        assert_eq!(message(error), "Server not initialized, please try again");
    }

    let server = TestServer::start("peer-reloads").await;
    let peer = peer_of(server.app);
    assert!(peer.reload_site_replication_config_handler(&mut none).await.1.is_none());
    assert!(peer.reload_pool_meta_handler(&mut none).await.1.is_none());
    assert!(peer.handler_clear_upload_id(&mut parameters(&[(PEER_REST_UPLOAD_ID, "upload-1")])).await.1.is_none());
    assert!(peer.handler_clear_upload_id(&mut none).await.1.is_none());
    assert!(peer.stop_rebalance_handler(&mut none).await.1.is_none());
    assert!(peer.load_transition_tier_config_handler(&mut none).await.1.is_none());
    let (_, error) = peer.load_rebalance_meta_handler(&mut parameters(&[(PEER_REST_START_REBALANCE, "perhaps")])).await;
    assert!(!message(error).is_empty(), "the start flag is read");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_makes_heads_lists_heals_and_deletes_buckets_on_the_local_drives() {
    let server = TestServer::start("peer-buckets").await;
    let peer = peer_of(server.app);
    let named = |bucket: &str| parameters(&[(PEER_S3_BUCKET, bucket)]);
    assert!(peer.make_bucket_handler(&mut named("photos")).await.1.is_none());
    let (info, error) = peer.head_bucket_handler(&mut named("photos")).await;
    assert!(error.is_none());
    assert_eq!(info.name, "photos");
    let (listed, error) = peer.list_buckets_handler(&mut BucketOptions::default()).await;
    assert!(error.is_none());
    assert_eq!(listed.val.as_ref().map(Vec::len), Some(1));
    let (healed, error) = peer.heal_bucket_handler(&mut named("photos")).await;
    assert!(error.is_none() && healed.val.is_some());
    assert!(peer.delete_bucket_handler(&mut named("photos")).await.1.is_none());
    assert!(peer.head_bucket_handler(&mut named("photos")).await.1.is_some(), "a bucket that was deleted is gone");
    for bucket in [".s3lite.sys"] {
        assert!(!message(peer.make_bucket_handler(&mut named(bucket)).await.1).is_empty(), "{bucket}");
        assert!(!message(peer.head_bucket_handler(&mut named(bucket)).await.1).is_empty(), "{bucket}");
        assert!(!message(peer.delete_bucket_handler(&mut named(bucket)).await.1).is_empty(), "{bucket}");
        assert!(!message(peer.heal_bucket_handler(&mut named(bucket)).await.1).is_empty(), "{bucket}");
    }
}
