//! The answers of the hubs that are not configured: site replication that is off, a node without peers, and the settings
//! of an API configuration that nobody changed. Each answer is the neutral one of its call: nothing to do, nothing found, or
//! the refusal that says so.
use s3lite_ctx::Ctx;
use s3lite_services::cmd::*;
use s3lite_testkit::services_server::TestServer;
use s3lite_time::Timestamp;
use std::time::Duration;

fn refused<T>(result: anyhow::Result<T>) -> bool {
    result.is_err_and(|error| error.to_string().contains("not configured"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_site_replication_that_is_off_refuses_what_needs_it_and_does_nothing_otherwise() {
    let server = TestServer::start("null-site").await;
    let (replication, objects, ctx) = (&server.app.repl, server.objects(), Ctx::background());
    let off = DisabledSiteReplication;

    assert!(!off.is_enabled() && off.site_name().is_empty() && off.deployment_id().is_empty());
    assert!(refused(off.get_cluster_info().await));
    assert!(!off.get_peer_for_upload("deployment").await.1);
    assert!(off.get_depl_id_for_endpoint("http://peer").is_err());
    off.iam_change_hook(Default::default()).await.unwrap();
    off.bucket_meta_hook(Default::default()).await.unwrap();
    off.make_bucket_hook("bucket", Default::default()).await.unwrap();
    off.delete_bucket_hook("bucket", false).await.unwrap();
    assert!(refused(off.add_peer_clusters(replication, Vec::new(), Default::default()).await));
    assert!(refused(off.edit_peer_cluster(replication, Default::default(), Default::default()).await));
    assert!(refused(off.remove_peer_cluster(replication, &objects, Default::default()).await));
    assert!(refused(off.site_replication_status(replication, &objects, Default::default()).await));
    assert!(refused(off.start_resync(replication, &objects, Default::default()).await));
    assert!(refused(off.cancel_resync(replication, &objects, Default::default()).await));
    off.heal_buckets(&objects).await.unwrap();
    off.heal_with_leadership(replication, &ctx, objects.clone(), Default::default()).await;
    off.heal_iam_deletions(&ctx).await.unwrap();
    off.peer_add_policy_handler("policy", None, Timestamp::now()).await.unwrap();
    off.peer_iam_user_change_handler(None, Timestamp::now()).await.unwrap();
    off.peer_group_info_change_handler(None, Timestamp::now()).await.unwrap();
    off.peer_svc_acc_change_handler(None, Timestamp::now()).await.unwrap();
    off.peer_policy_mapping_handler(None, Timestamp::now()).await.unwrap();
    off.peer_sts_acc_handler(None, Timestamp::now()).await.unwrap();
    let (item, outcome) = off.replication_item(&ctx, Default::default()).await;
    outcome.unwrap();
    assert!(item.type_.is_empty());
    assert!(refused(off.get_site_metrics().await));
    assert!(!off.state_snapshot().1);
    off.log_peer_failure("peer", "annotation", anyhow::anyhow!("failure"));
    assert!(off.get_site_client("deployment").await.is_err());
    off.peer_join_req(replication, Default::default()).await.unwrap();
    off.peer_edit_req(Default::default()).await.unwrap();
    off.internal_remove_req(replication, &objects, Default::default()).await.unwrap();
    off.peer_state_edit_req(Default::default()).await.unwrap();
    assert!(refused(off.site_replication_meta_info(replication, &objects, Default::default()).await));
    off.peer_replicate_iam_item(Default::default()).await.unwrap();
    off.peer_bucket_op(&objects, &Default::default()).await.unwrap();
    off.peer_replicate_bucket_item(Default::default()).await.unwrap();
    assert_eq!(off.get_idp_settings().await.ldap.is_ldap_enabled, false);
    assert_eq!(off.iam_revision_metrics().heal_failures.load(std::sync::atomic::Ordering::SeqCst), 0);
    std::sync::Arc::new(off).initialize(&ctx, objects).await.unwrap();
    assert!(refused(off.netperf(Duration::from_millis(1)).await));
    off.set_deps(SrDeps::of(server.app));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_without_peers_tells_nobody_and_hears_nothing() {
    let server = TestServer::start("null-peers").await;
    let (ctx, objects) = (Ctx::background(), server.objects());
    let alone = NoPeers;

    assert!(alone.delete_policy(&ctx, "p").await.is_empty());
    assert!(alone.load_policy(&ctx, "p").await.is_empty());
    assert!(alone.load_policy_mapping(&ctx, "u", REG_USER, false).await.is_empty());
    assert!(alone.delete_user(&ctx, "u").await.is_empty());
    assert!(alone.load_user_by_access_key(&ctx, "u", false).await.is_empty());
    assert!(alone.load_group(&ctx, "g").await.is_empty());
    assert!(alone.delete_service_account(&ctx, "k").await.is_empty());
    assert!(alone.load_service_account(&ctx, "k").await.is_empty());
    alone.load_bucket_metadata(&ctx, "bucket").await;
    alone.delete_bucket_metadata(&ctx, "bucket").await;
    alone.load_transition_tier_config(&ctx).await;
    alone.delete_upload_id(&ctx, "upload").await;
    alone.reload_pool_meta(&ctx).await;
    alone.stop_rebalance(&ctx).await;
    alone.load_rebalance_meta(&ctx, false).await;
    assert!(alone.signal_config_reload("api").await.is_empty());
    assert!(alone.signal_service_v2(Default::default(), true, None).await.is_empty());
    assert!(alone.service_freeze(&ctx, true).await.is_empty());
    assert!(alone.reload_site_replication_config(&ctx).await.is_empty());
    assert!(alone.get_cluster_all_bucket_stats(&ctx).await.is_empty());
    assert!(alone.get_cluster_bucket_stats(&ctx, "bucket").await.is_empty());
    assert!(alone.get_cluster_site_metrics(&ctx).await.is_empty());
    let _ = alone.get_last_day_tier_stats(&ctx).await;
    let _ = alone.get_bandwidth_reports(&ctx, &[]).await;
    assert!(alone.get_metrics(&ctx, Default::default(), Default::default()).await.is_empty());
    assert!(alone.get_resource_metrics(&ctx).await.is_none());
    assert!(alone.get_bucket_metrics(&ctx).await.is_none());
    assert!(alone.get_cluster_metrics(&ctx).await.is_none());
    let _ = alone.get_replication_mrf(&ctx, "bucket", "node").await;
    assert!(alone.get_cp_us(&ctx).await.is_empty() && alone.get_net_info(&ctx).await.is_empty() && alone.get_partitions(&ctx).await.is_empty());
    assert!(alone.get_os_info(&ctx).await.is_empty() && alone.get_mem_info(&ctx).await.is_empty());
    assert!(alone.get_proc_info(&ctx).await.is_empty() && alone.get_sys_config(&ctx).await.is_empty());
    assert!(alone.get_sys_services(&ctx).await.is_empty() && alone.get_sys_errors(&ctx).await.is_empty());
    assert!(alone.server_info(&ctx, false).await.is_empty());
    let info = alone.storage_info(&ctx, objects.as_ref(), false).await;
    assert_eq!(info.disks.len(), 4, "the drives of this node are all there are");
    let (states, failures) = alone.background_heal_status(&ctx).await;
    assert!(states.is_empty() && failures.is_empty());
    assert!(alone.get_locks(&ctx, "host").await.is_empty());
    assert!(alone.netperf(&ctx, Duration::from_millis(1)).await.is_empty());
    assert!(alone.speed_test(&ctx, Default::default()).await.is_empty());
    let _ = alone.drive_speed_test(&ctx, Default::default()).await;
    assert!(alone.peer_clients().is_empty() && alone.rest_client_from_hash("key").is_none());
    assert_eq!(alone.get_peer_online_count(), (0, 0));
}

#[test]
fn the_ports_of_an_api_configuration_answer_what_the_configuration_does() {
    let config = ApiConfig::default();
    assert_eq!(ApiRequestLimits::get_requests_pool(&config).is_some(), config.get_requests_pool().is_some());
    assert_eq!(ApiRequestLimits::get_requests_pool_capacity(&config), config.get_requests_pool_capacity());
    assert_eq!(ApiRequestLimits::get_cluster_deadline(&config), config.get_cluster_deadline());
    assert_eq!(ApiRequestLimits::permit_root_access(&config), config.permit_root_access());
    assert_eq!(ApiRequestLimits::get_cors_allow_origins(&config), config.get_cors_allow_origins());
    assert_eq!(ApiBackgroundSettings::get_stale_uploads_cleanup_interval(&config), config.get_stale_uploads_cleanup_interval());
    assert_eq!(ApiBackgroundSettings::get_stale_uploads_expiry(&config), config.get_stale_uploads_expiry());
    assert_eq!(ApiBackgroundSettings::get_delete_cleanup_interval(&config), config.get_delete_cleanup_interval());
    assert_eq!(ApiBackgroundSettings::get_transition_workers(&config), config.get_transition_workers());
    assert_eq!(ApiBackgroundSettings::get_replication_opts(&config).max_workers, config.get_replication_opts().max_workers);
    assert_eq!(ApiStorageSettings::odirect_enabled(&config), config.odirect_enabled());
    assert_eq!(ApiStorageSettings::get_list_quorum(&config), config.get_list_quorum());
    assert_eq!(ApiStorageSettings::is_sync_events_enabled(&config), config.is_sync_events_enabled());
    assert_eq!(ApiStorageSettings::get_object_max_versions(&config), config.get_object_max_versions());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_host_of_the_internode_clients_answers_from_the_process_and_a_state_without_a_replication_pool_does_nothing() {
    let server = TestServer::start("rpc-host").await;
    let host = rpc_host_of(server.app);
    assert!(!host.is_tls() && !host.is_dist_erasure());
    let _ = (host.internode_transport(), host.cached_auth_token()(), host.meta_prefix(), host.drive_max_timeout(), host.grid(), host.lock_grid(), host.srv_port());

    let bare: &'static AppState = Box::leak(Box::new(AppState::new()));
    let mut options = s3lite_ports::cmd::ObjectOptions::default();
    with_ilm_expiry_replication(bare, &Ctx::background(), &mut options, "bucket", "object");
    schedule_ilm_expiry_replication(bare, &Ctx::background(), server.objects(), &Default::default(), &Default::default());
}
