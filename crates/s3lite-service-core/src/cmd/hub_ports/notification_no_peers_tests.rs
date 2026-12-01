//! What the hub answers while the deployment has no peer nodes: every broadcast, report and metric stream of the
//! cluster comes back empty, and the peer directory names nobody.
use super::*;
use crate::admin_types;
use futures::FutureExt;
use s3lite_ctx::Ctx;
use std::time::Duration;

#[tokio::test]
async fn an_iam_change_is_not_carried_to_any_other_node() {
    let ctx = Ctx::background();
    let hub = NoPeers;
    assert!(hub.delete_policy(&ctx, "policy").await.is_empty());
    assert!(hub.load_policy(&ctx, "policy").await.is_empty());
    assert!(hub.load_policy_mapping(&ctx, "user", 0, true).await.is_empty());
    assert!(hub.delete_user(&ctx, "access-key").await.is_empty());
    assert!(hub.load_user_by_access_key(&ctx, "access-key", true).await.is_empty());
    assert!(hub.load_group(&ctx, "group").await.is_empty());
    assert!(hub.delete_service_account(&ctx, "access-key").await.is_empty());
    assert!(hub.load_service_account(&ctx, "access-key").await.is_empty());
}

#[tokio::test]
async fn a_bucket_metadata_or_pool_change_is_announced_to_nobody() {
    let ctx = Ctx::background();
    let hub = NoPeers;
    let broadcasts = async {
        hub.load_bucket_metadata(&ctx, "bucket").await;
        hub.delete_bucket_metadata(&ctx, "bucket").await;
        hub.load_transition_tier_config(&ctx).await;
        hub.delete_upload_id(&ctx, "upload-id").await;
        hub.reload_pool_meta(&ctx).await;
        hub.stop_rebalance(&ctx).await;
        hub.load_rebalance_meta(&ctx, true).await;
    };
    assert!(broadcasts.now_or_never().is_some(), "broadcasts complete without waiting for a peer");
    assert!(hub.peer_clients().is_empty());
    assert_eq!(hub.get_peer_online_count(), (0, 0));
}

#[tokio::test]
async fn a_service_signal_is_answered_without_being_forwarded() {
    let ctx = Ctx::background();
    let hub = NoPeers;
    assert!(hub.signal_config_reload("config-reload").await.is_empty());
    assert!(hub.signal_service_v2(crate::cmd::ServiceSignal::ServiceStop, true, None).await.is_empty());
    assert!(hub.service_freeze(&ctx, true).await.is_empty());
    assert!(hub.reload_site_replication_config(&ctx).await.is_empty(), "no peer holds a site replication config");
}

#[tokio::test]
async fn a_cluster_report_of_usage_names_no_bucket_and_no_tier() {
    let ctx = Ctx::background();
    let hub = NoPeers;
    assert!(hub.get_cluster_all_bucket_stats(&ctx).await.is_empty());
    assert!(hub.get_cluster_bucket_stats(&ctx, "bucket").await.is_empty());
    assert!(hub.get_cluster_site_metrics(&ctx).await.is_empty());
    assert!(hub.get_last_day_tier_stats(&ctx).await.is_empty(), "no node reported a tier day");
    let report = hub.get_bandwidth_reports(&ctx, &["bucket".to_string()]).await;
    assert!(report.bucket_stats.is_empty(), "the bandwidth monitor of this node has nothing to say either");
}

#[tokio::test]
async fn a_metric_stream_of_the_cluster_closes_at_once() {
    let ctx = Ctx::background();
    let hub = NoPeers;
    let options = crate::cmd::CollectMetricsOpts { hosts: ["host1".to_string()].into_iter().collect(), ..Default::default() };
    assert!(hub.get_metrics(&ctx, admin_types::MetricType::default(), options).await.is_empty(), "asking the hosts for their figures reaches no host");
    assert!(hub.get_resource_metrics(&ctx).await.is_none(), "nobody streams resource metrics");
    assert!(hub.get_bucket_metrics(&ctx).await.is_none());
    assert!(hub.get_cluster_metrics(&ctx).await.is_none());
    let mut failures = hub.get_replication_mrf(&ctx, "bucket", "node").await;
    assert!(failures.try_recv().is_err(), "the most recent replication failures of a peer are not there to stream");
}

#[tokio::test]
async fn the_hardware_and_system_info_of_the_cluster_is_empty() {
    let ctx = Ctx::background();
    let hub = NoPeers;
    assert!(hub.get_cp_us(&ctx).await.is_empty());
    assert!(hub.get_net_info(&ctx).await.is_empty());
    assert!(hub.get_partitions(&ctx).await.is_empty());
    assert!(hub.get_os_info(&ctx).await.is_empty());
    assert!(hub.get_mem_info(&ctx).await.is_empty());
    assert!(hub.get_proc_info(&ctx).await.is_empty());
    assert!(hub.get_sys_config(&ctx).await.is_empty());
    assert!(hub.get_sys_services(&ctx).await.is_empty());
    assert!(hub.get_sys_errors(&ctx).await.is_empty());
    assert!(hub.server_info(&ctx, true).await.is_empty(), "no peer answers the properties of its server");
}

#[tokio::test]
async fn the_background_heal_of_the_cluster_and_the_locks_of_a_host_are_empty() {
    let ctx = Ctx::background();
    let hub = NoPeers;
    let (heal_states, errors) = hub.background_heal_status(&ctx).await;
    assert!(heal_states.is_empty() && errors.is_empty(), "no peer runs a background heal");
    assert!(hub.get_locks(&ctx, "host1").await.is_empty(), "only this node holds namespace locks");
}

#[tokio::test]
async fn a_speed_or_network_test_of_the_cluster_runs_on_no_node() {
    let ctx = Ctx::background();
    let hub = NoPeers;
    assert!(hub.netperf(&ctx, Duration::from_millis(1)).await.is_empty());
    assert!(hub.speed_test(&ctx, crate::cmd::SpeedTestOpts { object_size: 1_024, ..Default::default() }).await.is_empty());
    let mut results = hub.drive_speed_test(&ctx, admin_types::DriveSpeedTestOpts { serial: true, ..Default::default() }).await;
    assert!(results.try_recv().is_err(), "no drive of a peer is benchmarked");
}

#[test]
fn the_peer_directory_of_a_hub_without_peers_names_nobody() {
    let hub = NoPeers;
    assert!(hub.peer_clients().is_empty());
    assert!(hub.rest_client_from_hash("a1b2c3").is_none(), "no hash names a client");
    assert_eq!(hub.get_peer_online_count(), (0, 0), "no peer is online and none exists");
}
