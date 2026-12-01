use super::*;
use std::time::SystemTime;

#[test]
fn a_new_node_has_separate_network_and_request_counters() {
    let node = AppState::new();
    let other = AppState::new();
    let telemetry = &node.tele;
    telemetry.conn_stats.inc_s3_input_bytes(512);
    telemetry.conn_stats.inc_internode_output_bytes(128);
    telemetry.bucket_conn_stats.inc_s3_input_bytes("records", 512);
    telemetry
        .bucket_http_stats
        .update_http_stats("records", "GetObject", None);
    telemetry.http_stats.total_s3_requests.inc("GetObject");

    let network = telemetry.conn_stats.to_server_conn_stats();
    assert_eq!((network.s3_input_bytes, network.internode_output_bytes), (512, 128));
    assert_eq!(other.tele.conn_stats.to_server_conn_stats().s3_input_bytes, 0);
    let bucket = telemetry.bucket_conn_stats.get_s3_in_out_bytes().unwrap();
    assert_eq!(bucket["records"].in_, 512);
    assert!(other.tele.bucket_conn_stats.get_s3_in_out_bytes().is_none());
    let bucket_http = telemetry.bucket_http_stats.load("records");
    assert_eq!(bucket_http.current_s3_requests.api_stats.read()["GetObject"], 1);
    assert!(other.tele.bucket_http_stats.http_stats.read().is_empty());
    assert_eq!(telemetry.http_stats.total_s3_requests.api_stats.read()["GetObject"], 1);
    assert!(other.tele.http_stats.total_s3_requests.api_stats.read().is_empty());
}

#[test]
fn drive_metrics_begin_empty_and_have_no_recorded_refresh() {
    let telemetry = TeleState::new();
    assert_eq!(*telemetry.last_drive_stats_refresh.read(), SystemTime::UNIX_EPOCH);
    assert!(telemetry.latest_drive_stats.read().is_empty());
    assert!(telemetry.os_metrics.report().life_time_ops.is_none());
    assert!(telemetry.os_metrics.report().last_minute.operations.is_none());
    assert!(telemetry.resource_collector.read().is_none());
    assert!(telemetry.resource_metrics_groups.read().is_empty());
    assert!(telemetry.resource_metrics_help_map.read().is_empty());
    assert!(telemetry.resource_metrics_map.read().is_empty());
}

#[tokio::test(start_paused = true)]
async fn background_cleanup_throttles_skip_small_waits_and_cap_expensive_work() {
    use std::time::Duration;

    let app = AppState::new();
    let ctx = s3lite_ctx::Ctx::background();
    for sleeper in [&*app.scanner.delete_cleanup_sleeper, &*app.scanner.delete_multipart_cleanup_sleeper] {
        assert!(!sleeper.is_scanner);
        assert_eq!(sleeper.sleep(&ctx, Duration::from_micros(1)).await, None);
        assert_eq!(sleeper.sleep(&ctx, Duration::from_secs(1)).await, Some(Duration::from_millis(25)));
    }
}

#[test]
fn metrics_collectors_and_peer_metric_groups_begin_unregistered() {
    let telemetry = TeleState::new();
    assert!(telemetry.bucket_collector.read().is_none());
    assert!(telemetry.cluster_collector.read().is_none());
    assert!(telemetry.node_collector.read().is_none());
    assert!(telemetry.bucket_peer_metrics_groups.read().is_empty());
    assert!(telemetry.peer_metrics_groups.read().is_empty());
}

#[test]
fn the_scanner_has_separate_save_and_multipart_concurrency_limits() {
    let app = AppState::new();
    let scanner = &app.scanner;
    let _saves = scanner.max_concurrent_scanner_saves.try_acquire_many(4).unwrap();
    assert!(scanner.max_concurrent_scanner_saves.try_acquire().is_err());
    let _multipart = scanner.multipart_scan_slots.try_acquire_many(2).unwrap();
    assert!(scanner.multipart_scan_slots.try_acquire().is_err());
}
