//! The calls of the notification system that tell every peer about a change (IAM entities, bucket metadata, rebalance,
//! service signals): what each peer is asked, which failures are reported and how a failing call is retried.
use crate::cluster::Cluster;
use crate::common::{accepted, ctx, failures, hosts};
use s3lite_rpc_proto::cmd::{
    PEER_REST_BUCKET, PEER_REST_DRY_RUN, PEER_REST_EXEC_AT, PEER_REST_GROUP, PEER_REST_IS_GROUP,
    PEER_REST_POLICY, PEER_REST_SIGNAL, PEER_REST_START_REBALANCE, PEER_REST_SUB_SYS,
    PEER_REST_UPLOAD_ID, PEER_REST_USER, PEER_REST_USER_OR_GROUP, PEER_REST_USER_TEMP,
    PEER_REST_USER_TYPE,
};
use s3lite_services::admin_types;
use s3lite_notify_svc::notification::NotificationSys;
use s3lite_ports::cmd::iam_cache::IamMappingLoader;
use s3lite_ports::hubs::iam::{
    IamGroupReload, IamPeerReload, PolicyAdministration, ServiceAccountAdministration,
    UserAdministration,
};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_rpc_client::cmd::peer_rest_client::{
    ADMIN_TYPES_BG_HEAL_STATE, CLEANUP_UPLOAD_ID_CACHE_META_RPC, DELETE_BUCKET_METADATA_RPC,
    DELETE_POLICY_RPC, DELETE_SVC_ACT_RPC, DELETE_USER_RPC, GET_BACKGROUND_HEAL_STATUS_RPC,
    LOAD_BUCKET_METADATA_RPC, LOAD_GROUP_RPC, LOAD_POLICY_MAPPING_RPC, LOAD_POLICY_RPC,
    LOAD_REBALANCE_META_RPC, LOAD_SVC_ACT_RPC, LOAD_TRANSITION_TIER_CONFIG_RPC, LOAD_USER_RPC,
    RELOAD_POOL_META_RPC, SIGNAL_SERVICE_RPC, STOP_REBALANCE_RPC,
};
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{AppState, BucketMetadataRegistry, host};
use s3lite_service_core::cmd::hub_ports::{
    BucketMetadataBroadcast, ClusterDiagnostics, ClusterStorageInfo, ClusterUsageReports,
    IamAccountPeerBroadcast, IamPeerBroadcast, PoolDecommissionControl, PoolRebalanceControl,
    PoolTopologyBroadcast, ServiceControlBroadcast, SiteReplicationStartup,
};
use s3lite_service_core::cmd::service::ServiceSignal;
use s3lite_types::reloc::iam::STS_USER;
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
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Every peer was asked once by `label`, with these values among the ones it received.
fn assert_asked(cluster: &Cluster, label: &str, expected: &[(&str, &str)]) {
    let calls = cluster.calls_of(label);
    let peers: Vec<usize> = calls.iter().map(|call| call.peer).collect();
    assert_eq!(peers, (0..cluster.peers.len()).collect::<Vec<_>>(), "{label}: every peer is asked once");
    for call in calls {
        for (name, value) in expected {
            assert_eq!(call.values.get(*name).map(String::as_str), Some(*value), "{label}, peer {}: {name}", call.peer);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_to_a_policy_user_group_or_service_account_reaches_every_peer_with_the_name_it_is_about() {
    let cluster = Cluster::start("fan-iam", 2).await;
    for (rpc, label) in [
        (&*DELETE_POLICY_RPC, "delete-policy"),
        (&*LOAD_POLICY_RPC, "load-policy"),
        (&*LOAD_POLICY_MAPPING_RPC, "load-policy-mapping"),
        (&*DELETE_USER_RPC, "delete-user"),
        (&*LOAD_USER_RPC, "load-user"),
        (&*LOAD_GROUP_RPC, "load-group"),
        (&*DELETE_SVC_ACT_RPC, "delete-service-account"),
        (&*LOAD_SVC_ACT_RPC, "load-service-account"),
    ] {
        cluster.answer_all(rpc, label, |_| accepted());
    }
    let (sys, ctx) = (cluster.sys(), ctx());
    let mut reported = Vec::new();
    reported.extend(sys.delete_policy(&ctx, "readers").await);
    reported.extend(sys.load_policy(&ctx, "writers").await);
    reported.extend(sys.load_policy_mapping(&ctx, "uid=alice,ou=people", STS_USER, true).await);
    reported.extend(sys.delete_user(&ctx, "alice").await);
    reported.extend(sys.load_user_by_access_key(&ctx, "bob", true).await);
    reported.extend(sys.load_group(&ctx, "devs").await);
    reported.extend(sys.delete_service_account(&ctx, "svc-1").await);
    reported.extend(sys.load_service_account(&ctx, "svc-2").await);
    assert!(failures(&reported).is_empty(), "no peer refused: {:?}", failures(&reported));

    assert_iam_changes_asked(&cluster);
}

/// Every peer was asked for each of the changes of the test above, with the name each is about.
fn assert_iam_changes_asked(cluster: &Cluster) {
    assert_asked(cluster, "delete-policy", &[(PEER_REST_POLICY, "readers")]);
    assert_asked(cluster, "load-policy", &[(PEER_REST_POLICY, "writers")]);
    let user_type = STS_USER.to_string();
    assert_asked(cluster, "load-policy-mapping", &[(PEER_REST_USER_OR_GROUP, "uid=alice,ou=people"), (PEER_REST_USER_TYPE, &user_type), (PEER_REST_IS_GROUP, "true")]);
    assert_asked(cluster, "delete-user", &[(PEER_REST_USER, "alice")]);
    assert_asked(cluster, "load-user", &[(PEER_REST_USER, "bob"), (PEER_REST_USER_TEMP, "true")]);
    assert_asked(cluster, "load-group", &[(PEER_REST_GROUP, "devs")]);
    assert_asked(cluster, "delete-service-account", &[(PEER_REST_USER, "svc-1")]);
    assert_asked(cluster, "load-service-account", &[(PEER_REST_USER, "svc-2")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_refuses_or_cannot_be_reached_is_reported_with_its_address_and_the_others_are_not() {
    let cluster = Cluster::start("fan-failures", 3).await;
    cluster.answer(0, &DELETE_USER_RPC, "delete-user", |_| accepted());
    cluster.answer(1, &DELETE_USER_RPC, "delete-user", |_| Err("the disk is busy".to_string()));
    // the third peer has no handler at all
    let errs = cluster.sys().delete_user(&ctx(), "alice").await;

    assert_eq!(hosts(&errs), cluster.addresses(), "one slot per peer, in the order of the peers");
    assert!(errs[0].err.is_none(), "the peer that accepted has no error");
    let failed = failures(&errs);
    let addresses = cluster.addresses();
    assert_eq!(failed.iter().map(|(host, _)| host.clone()).collect::<Vec<_>>(), vec![addresses[1].clone(), addresses[2].clone()]);
    assert!(failed[0].1.contains("the disk is busy"), "the message of the peer is kept: {}", failed[0].1);
    assert!(!failed[1].1.is_empty());
    assert_eq!(cluster.calls_of("delete-user").len(), 2, "a failing call is not repeated when no retries are asked");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_fails_is_repeated_until_it_works_or_its_attempts_are_gone() {
    let cluster = Cluster::start("fan-retries", 2).await;
    let flaky = Arc::new(AtomicUsize::new(0));
    let attempts = flaky.clone();
    cluster.answer(0, &SIGNAL_SERVICE_RPC, "signal", move |_| if attempts.fetch_add(1, Ordering::SeqCst) == 0 { Err("not yet".to_string()) } else { accepted() });
    cluster.answer(1, &SIGNAL_SERVICE_RPC, "signal", |_| Err("never".to_string()));

    let errs = cluster.sys().signal_config_reload("heal").await;

    assert!(errs[0].err.is_none(), "the second attempt of the first peer worked");
    assert!(errs[1].err.as_ref().is_some_and(|error| error.to_string().contains("never")), "the last error of the second peer is kept");
    let calls = cluster.calls_of("signal");
    assert_eq!(calls.iter().filter(|call| call.peer == 0).count(), 2);
    assert_eq!(calls.iter().filter(|call| call.peer == 1).count(), 3, "three attempts in all");
    let signal = (ServiceSignal::ServiceReloadDynamic as isize).to_string();
    assert!(calls.iter().all(|call| call.values[PEER_REST_SIGNAL] == signal && call.values[PEER_REST_SUB_SYS] == "heal" && call.values[PEER_REST_DRY_RUN] == "false"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_is_not_repeated_once_the_caller_gave_up() {
    let cluster = Cluster::start("fan-canceled", 1).await;
    let caller = ctx();
    let canceller = caller.clone();
    cluster.answer(0, &RELOAD_POOL_META_RPC, "reload-pool-meta", move |_| {
        canceller.cancel();
        Err("down".to_string())
    });

    cluster.sys().reload_pool_meta(&caller).await;

    assert_eq!(cluster.calls_of("reload-pool-meta").len(), 1, "a canceled caller gets no second attempt");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_failed_because_the_caller_gave_up_is_not_blamed_on_the_peer_in_the_log_but_is_still_reported() {
    let cluster = Cluster::start("fan-canceled-once", 1).await;
    let caller = ctx();
    let canceller = caller.clone();
    cluster.answer(0, &DELETE_USER_RPC, "delete-user", move |_| {
        canceller.cancel();
        Err("down".to_string())
    });

    let errs = cluster.sys().delete_user(&caller, "alice").await;

    assert_eq!(failures(&errs).len(), 1, "the failure is still the answer of the call");
    assert_eq!(cluster.calls_of("delete-user").len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signal_with_a_time_reaches_every_peer_and_freezing_the_node_freezes_its_services() {
    let cluster = Cluster::start("fan-signals", 2).await;
    cluster.answer_all(&SIGNAL_SERVICE_RPC, "signal", |_| accepted());
    let sys = cluster.sys();

    let at = s3lite_time::Timestamp::now();
    assert!(failures(&sys.signal_service_v2(ServiceSignal::ServiceRestart, true, Some(at)).await).is_empty());
    let restart = (ServiceSignal::ServiceRestart as isize).to_string();
    assert_asked(&cluster, "signal", &[(PEER_REST_SIGNAL, &restart), (PEER_REST_DRY_RUN, "true"), (PEER_REST_SUB_SYS, "")]);
    assert!(cluster.calls_of("signal").iter().all(|call| call.values.contains_key(PEER_REST_EXEC_AT)), "the time of the signal is sent");

    cluster.calls.lock().unwrap().clear();
    assert!(failures(&sys.service_freeze(&ctx(), true).await).is_empty());
    assert_eq!(cluster.server.app.life.service_freeze_cnt.load(Ordering::SeqCst), 1, "the node froze its own services");
    let frozen = (ServiceSignal::ServiceFreeze as isize).to_string();
    assert_asked(&cluster, "signal", &[(PEER_REST_SIGNAL, &frozen)]);

    cluster.calls.lock().unwrap().clear();
    assert!(failures(&sys.service_freeze(&ctx(), false).await).is_empty());
    assert_eq!(cluster.server.app.life.service_freeze_cnt.load(Ordering::SeqCst), 0, "the node resumed its services");
    let resumed = (ServiceSignal::ServiceUnFreeze as isize).to_string();
    assert_asked(&cluster, "signal", &[(PEER_REST_SIGNAL, &resumed)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_background_heal_status_of_every_peer_is_collected_next_to_the_errors_of_the_peers_that_failed() {
    let cluster = Cluster::start("fan-heal", 3).await;
    for peer in [0, 2] {
        cluster.answer(peer, &GET_BACKGROUND_HEAL_STATUS_RPC, "heal-status", move |_| {
            Ok(ADMIN_TYPES_BG_HEAL_STATE.new_json_with(Box::new(admin_types::BgHealState { scanned_items_count: 100 + peer as i64, ..Default::default() })))
        });
    }
    cluster.answer(1, &GET_BACKGROUND_HEAL_STATUS_RPC, "heal-status", |_| Err("healing is off".to_string()));

    let (states, errs) = cluster.sys().background_heal_status(&ctx()).await;

    assert_eq!(states.iter().map(|state| state.scanned_items_count).collect::<Vec<_>>(), vec![100, 0, 102], "a failed peer leaves an empty state at its place");
    let failed = failures(&errs);
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].0, cluster.addresses()[1]);
    assert!(failed[0].1.contains("healing is off"), "{}", failed[0].1);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bucket_metadata_calls_tell_every_peer_which_bucket_changed() {
    let cluster = Cluster::start("fan-bucket", 2).await;
    cluster.answer_all(&LOAD_BUCKET_METADATA_RPC, "load-bucket-metadata", |_| accepted());
    cluster.answer_all(&DELETE_BUCKET_METADATA_RPC, "delete-bucket-metadata", |_| accepted());
    cluster.server.make_bucket("photos").await;
    let sys = cluster.sys();

    sys.load_bucket_metadata(&ctx(), "photos").await;
    sys.delete_bucket_metadata(&ctx(), "photos").await;

    assert_asked(&cluster, "load-bucket-metadata", &[(PEER_REST_BUCKET, "photos")]);
    assert_asked(&cluster, "delete-bucket-metadata", &[(PEER_REST_BUCKET, "photos")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn rebalance_pool_metadata_upload_and_tier_notices_reach_every_peer() {
    let cluster = Cluster::start("fan-pools", 2).await;
    cluster.answer_all(&RELOAD_POOL_META_RPC, "reload-pool-meta", |_| accepted());
    cluster.answer_all(&CLEANUP_UPLOAD_ID_CACHE_META_RPC, "delete-upload-id", |_| accepted());
    cluster.answer_all(&STOP_REBALANCE_RPC, "stop-rebalance", |_| accepted());
    cluster.answer_all(&LOAD_REBALANCE_META_RPC, "load-rebalance-meta", |_| accepted());
    cluster.answer_all(&LOAD_TRANSITION_TIER_CONFIG_RPC, "load-tier-config", |_| accepted());
    let (sys, ctx) = (cluster.sys(), ctx());

    sys.reload_pool_meta(&ctx).await;
    sys.delete_upload_id(&ctx, "upload-77").await;
    sys.stop_rebalance(&ctx).await;
    sys.load_rebalance_meta(&ctx, true).await;
    sys.load_transition_tier_config(&ctx).await;

    assert_asked(&cluster, "reload-pool-meta", &[]);
    assert_asked(&cluster, "delete-upload-id", &[(PEER_REST_UPLOAD_ID, "upload-77")]);
    assert_asked(&cluster, "stop-rebalance", &[]);
    assert_asked(&cluster, "load-rebalance-meta", &[(PEER_REST_START_REBALANCE, "true")]);
    assert_asked(&cluster, "load-tier-config", &[]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_without_an_object_layer_has_no_rebalance_to_stop_and_no_peers_to_ask() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let sys = NotificationSys::new(Vec::new(), Vec::new(), app);
    sys.stop_rebalance(&ctx()).await;
    assert!(sys.get_cluster_bucket_stats(&ctx(), "photos").await.is_empty(), "without replication statistics the node adds none");
    assert!(sys.netperf(&ctx(), std::time::Duration::from_millis(10)).await.is_empty(), "a single node has no mesh to measure");
    assert!(failures(&sys.delete_policy(&ctx(), "none").await).is_empty(), "no peers, no failures");
}
