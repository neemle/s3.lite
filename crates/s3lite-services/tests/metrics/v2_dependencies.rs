//! The v2 groups that report only when a service they depend on is up: the KMS, the lock server of a distributed
//! deployment, the log targets.
use s3lite_services::cmd::iam_system;
use crate::fake_target::{self, FakeTarget};
use anyhow::anyhow;
use crate::support::{V3Scrape, cluster, node, node_scrape, refresh};
use s3lite_batch::batch_job_info::BatchJobInfo;
use s3lite_batch::batch_ports::BatchSlots;
use s3lite_crypto::internal::kms;
use s3lite_iam::{AuthPorts, IamStoreSlots};
use s3lite_ilm::bucket_lifecycle::init_background_expiry;
use s3lite_notify::internal::event::target;
use s3lite_ports::hubs::iam::IamRefreshStatistics;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_service_core::cmd::{BucketVersioningQueries, new_local_locker, url};
use s3lite_service_core::cmd::hub_ports::{KmsAccess, NotificationTargets, TierConfigEditing};
use s3lite_site_repl::site_replication::site_replication_system;
use s3lite_testkit::services_server::TestServer;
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
use s3lite_services::internal::config::identity::plugin as idplugin;
use s3lite_bucket_rules::internal::event::{Event, TargetID};
use s3lite_notify::internal::event::EventTarget;
use s3lite_services::internal::store;
use std::sync::Arc;
use std::sync::atomic::Ordering;

#[tokio::test(flavor = "multi_thread")]
async fn the_kms_is_reported_online_with_the_counters_of_its_requests() {
    let server = node("metrics-dep-kms").await;
    let kms = s3lite_crypto::internal::kms::new_builtin("test-key", &[7_u8; 32]).expect("a builtin KMS");
    *server.app.cells.cfg.kms.write() = Some(Arc::new(*kms));
    refresh(&server);
    let exposition = cluster(&server).await;
    assert_eq!(exposition.value("minio_cluster_kms_online", &[]), 1.0);
    assert_eq!(exposition.value("minio_cluster_kms_request_success", &[]), 0.0);
    assert_eq!(exposition.value("minio_cluster_kms_request_error", &[]), 0.0);
    assert_eq!(exposition.value("minio_cluster_kms_request_failure", &[]), 0.0);
    assert_eq!(exposition.kind("minio_cluster_kms_request_success"), Some("counter"));
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_kms_nothing_is_reported_about_it() {
    let server = node("metrics-dep-nokms").await;
    let exposition = cluster(&server).await;
    assert!(!exposition.has("minio_cluster_kms_online") && !exposition.has("minio_cluster_kms_request_success"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_distributed_node_reports_its_locks_and_its_internode_traffic() {
    let server = node("metrics-dep-dist").await;
    let app = server.app;
    app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    *app.infra.lock_server.write() = Some(Arc::new(new_local_locker(app)));
    app.tele.conn_stats.inc_internode_input_bytes(33);
    app.tele.conn_stats.inc_internode_output_bytes(44);
    refresh(&server);
    let exposition = node_scrape(&server).await;
    app.cells.rt.is_dist_erasure.store(false, Ordering::SeqCst);
    assert_eq!(exposition.value("minio_locks_total", &[]), 0.0);
    assert_eq!(exposition.value("minio_locks_write_total", &[]), 0.0);
    assert_eq!(exposition.value("minio_locks_read_total", &[]), 0.0);
    assert_eq!(exposition.value("minio_inter_node_traffic_received_bytes", &[]), 33.0);
    assert_eq!(exposition.value("minio_inter_node_traffic_sent_bytes", &[]), 44.0);
    for name in ["errors_total", "dial_errors", "dial_avg_time"] {
        assert!(exposition.has(&format!("minio_inter_node_traffic_{name}")), "{name}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_single_node_reports_no_locks() {
    let server = node("metrics-dep-single").await;
    assert!(!node_scrape(&server).await.has("minio_locks_total"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_log_targets_are_reported_as_webhooks_and_as_audit_targets() {
    let (server, _alone) = fake_target::node_with_targets("metrics-dep-webhook", vec![FakeTarget::http("system-hook", 2, 20, 1, true)], vec![FakeTarget::http("audit-hook", 5, 50, 4, false)]).await;
    let exposition = cluster(&server).await;
    let audit_hook = [("name", "audit-hook"), ("endpoint", "http://audit-hook.example.com/log")];
    assert_eq!(exposition.value("minio_cluster_webhook_online", &audit_hook), 0.0);
    assert_eq!(exposition.value("minio_cluster_webhook_queue_length", &audit_hook), 5.0);
    assert_eq!(exposition.value("minio_cluster_webhook_total_messages", &audit_hook), 50.0);
    assert_eq!(exposition.value("minio_cluster_webhook_failed_messages", &audit_hook), 4.0);
    assert_eq!(exposition.value("minio_cluster_webhook_online", &[("name", "system-hook")]), 1.0);
    let node_scrape = node_scrape(&server).await;
    assert_eq!(node_scrape.value("minio_audit_target_queue_length", &[("target_id", "audit_http_1")]), 5.0);
    assert_eq!(node_scrape.value("minio_audit_total_messages", &[("target_id", "audit_http_1")]), 50.0);
    assert_eq!(node_scrape.value("minio_audit_failed_messages", &[("target_id", "sys_http_0")]), 1.0);
}

/// Starts an authentication plugin that nobody listens for: it is reported with what its health checks found.
pub fn start_plugin(server: &TestServer) {
    let url = s3lite_services::pkg::net::parse_url("http://127.0.0.1:9/authenticate").expect("a URL");
    let args = idplugin::Args { url: Some(url), auth_token: "plugin-token".to_string(), ..Default::default() };
    let plugin = idplugin::new(s3lite_ctx::Ctx::background().to_token(), args).expect("a plugin");
    *server.app.iam.auth_n_plugin.write() = Some(plugin);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_iam_of_the_node_is_reported_once_an_authentication_plugin_is_configured() {
    let server = node("metrics-dep-plugin").await;
    assert!(!cluster(&server).await.has("minio_node_iam_sync_successes"), "no plugin: no node metrics of the IAM");
    start_plugin(&server);
    refresh(&server);
    let exposition = cluster(&server).await;
    assert!(exposition.value("minio_node_iam_sync_successes", &[]) >= 1.0);
    assert_eq!(exposition.value("minio_node_iam_sync_failures", &[]), 0.0);
    assert!(exposition.has("minio_node_iam_last_sync_duration_millis") && exposition.has("minio_node_iam_since_last_sync_millis"));
    for name in ["plugin_authn_service_total_requests_minute", "plugin_authn_service_failed_requests_minute", "plugin_authn_service_succ_avg_rtt_ms_minute", "plugin_authn_service_succ_max_rtt_ms_minute", "plugin_authn_service_last_succ_seconds", "plugin_authn_service_last_fail_seconds"] {
        assert!(exposition.has(&format!("minio_node_iam_{name}")), "{name}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_v3_iam_group_reports_the_reachability_of_the_plugin() {
    let server = node("metrics-dep-plugin-v3").await;
    start_plugin(&server);
    let exposition = V3Scrape::of(&server).scrape("/cluster/iam", &[]).expect("the iam group");
    assert!(exposition.value("minio_cluster_iam_plugin_authn_service_last_succ_seconds", &[]) > 0.0);
    assert!(exposition.value("minio_cluster_iam_plugin_authn_service_last_fail_seconds", &[]) > 0.0);
}

/// A notification target that is configured and has nothing queued.
struct IdleTarget(TargetID);

impl EventTarget for IdleTarget {
    fn id(&self) -> TargetID {
        self.0.clone()
    }

    fn is_active(&self) -> anyhow::Result<bool> {
        Ok(true)
    }

    fn save(&self, _event: Event) -> anyhow::Result<()> {
        Ok(())
    }

    fn send_from_store(&self, _key: store::Key) -> anyhow::Result<()> {
        Ok(())
    }

    fn close(&self) -> anyhow::Result<()> {
        Ok(())
    }

    fn store(&self) -> Option<&dyn store::Store<Event>> {
        None
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn every_notification_target_is_reported_with_its_own_counters() {
    let server = node("metrics-dep-notify").await;
    let notifier = server.app.notify.event_notifier.read().clone().expect("the event notifier");
    notifier.target_list().add_entry(vec![Arc::new(IdleTarget(TargetID { id: "1".to_string(), name: "webhook".to_string() }))]).expect("the target is added");
    refresh(&server);
    let exposition = node_scrape(&server).await;
    let target = [("target_id", "1"), ("target_name", "webhook")];
    for name in ["target_total_events", "target_failed_events", "target_current_send_in_progress", "target_queue_length"] {
        assert_eq!(exposition.value(&format!("minio_notify_{name}"), &target), 0.0, "{name}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_iam_that_never_synced_reports_no_time_since_the_last_sync() {
    let server = node("metrics-dep-iam-unsynced").await;
    start_plugin(&server);
    iam_system(&server.app.iam).last_refresh_time_unix_nano.store(0, Ordering::SeqCst);
    refresh(&server);
    assert_eq!(cluster(&server).await.value("minio_node_iam_since_last_sync_millis", &[]), 0.0);
    assert!(!V3Scrape::of(&server).scrape("/cluster/iam", &[]).expect("the iam group").has("minio_cluster_iam_since_last_sync_millis"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_lifecycle_queues_are_reported_once_the_expiry_state_is_up() {
    let server = node("metrics-dep-expiry").await;
    init_background_expiry(server.app, s3lite_ctx::Ctx::background(), server.objects());
    refresh(&server);
    let exposition = cluster(&server).await;
    assert!(exposition.has("minio_node_ilm_expiry_pending_tasks"));
    assert!(exposition.value("minio_node_ilm_expiry_num_workers", &[]) >= 0.0);
    let v3 = V3Scrape::of(&server).scrape("/ilm", &[]).expect("the lifecycle group");
    assert!(v3.series.is_empty(), "no task is pending, and nothing that is zero is exported");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_batch_job_is_reported_with_the_objects_it_completed_and_failed() {
    let server = node("metrics-dep-batch").await;
    let job = BatchJobInfo { job_id: "job-1".to_string(), job_type: "replicate".to_string(), bucket: "src".to_string(), objects: 5, objects_failed: 1, ..Default::default() };
    server.app.batch.job_metrics().metrics.write().insert("job-1".to_string(), job);
    refresh(&server);
    let exposition = cluster(&server).await;
    let labels = [("bucket", "src"), ("jobId", "job-1")];
    assert_eq!(exposition.value("minio_bucket_batch_replicate_objects", &labels), 5.0);
    assert_eq!(exposition.value("minio_bucket_batch_replicate_objects_failed", &labels), 1.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_distributed_node_reports_the_locks_of_the_process_in_the_v3_group() {
    let server = node("metrics-dep-locks-v3").await;
    server.app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    *server.app.infra.lock_server.write() = Some(Arc::new(new_local_locker(server.app)));
    let exposition = V3Scrape::of(&server).scrape("/system/process", &[]).expect("the process group");
    *server.app.infra.lock_server.write() = None;
    let without_lock_server = V3Scrape::of(&server).scrape("/system/process", &[]).expect("the process group");
    server.app.cells.rt.is_dist_erasure.store(false, Ordering::SeqCst);
    assert!(exposition.has("minio_system_process_go_routine_total") && without_lock_server.has("minio_system_process_go_routine_total"));
    assert!(!exposition.has("minio_system_process_locks_read_total"), "no lock is held, and zero is not exported");
}

#[tokio::test(flavor = "multi_thread")]
async fn site_replication_without_peers_reports_the_site_with_zero_replication() {
    let server = node("metrics-dep-site").await;
    *site_replication_system(&server.app.repl).enabled.write() = true;
    refresh(&server);
    let exposition = cluster(&server).await;
    assert_eq!(exposition.value("minio_cluster_replication_received_bytes", &[]), 0.0);
    assert_eq!(exposition.value("minio_cluster_replication_proxied_head_requests_failures", &[]), 0.0);
}
