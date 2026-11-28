//! The legacy collectors of a node whose services are not up: they report what they can and nothing else.

use crate::cmd::{
    AppState, bucket_usage_metrics_prometheus, healing_metrics_prometheus,
    network_metrics_prometheus,
};
use std::collections::HashMap;
fn bare() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[test]
fn a_node_without_background_heal_reports_no_self_heal_metrics() {
    let mut samples = Vec::new();
    healing_metrics_prometheus(&bare().heal, &mut samples);
    assert!(samples.is_empty());
}

#[test]
fn a_node_without_object_layer_reports_no_bucket_usage() {
    let mut samples = Vec::new();
    bucket_usage_metrics_prometheus(&bare().infra, &bare().repl, &mut samples);
    assert!(samples.is_empty());
}

#[test]
fn the_network_traffic_is_reported_for_the_internode_and_the_s3_directions() {
    let app = bare();
    app.tele.conn_stats.inc_s3_input_bytes(1);
    app.tele.conn_stats.inc_s3_output_bytes(2);
    app.tele.conn_stats.inc_internode_input_bytes(3);
    app.tele.conn_stats.inc_internode_output_bytes(4);
    let mut samples = Vec::new();
    network_metrics_prometheus(&app.tele, &mut samples);
    let by_name: HashMap<&str, f64> = samples.iter().map(|sample| (sample.name.as_str(), sample.value)).collect();
    assert_eq!(by_name, HashMap::from([("internode_tx_bytes_total", 4.0), ("internode_rx_bytes_total", 3.0), ("s3_tx_bytes_total", 2.0), ("s3_rx_bytes_total", 1.0)]));
}

#[test]
fn the_legacy_scrape_exports_live_request_and_connection_counters() {
    use crate::internal::http::ResponseStats;
    use crate::{NoPeers, init_metrics, metrics_legacy_scrape};
    use std::sync::Arc;
    use std::time::Duration;

    let app = bare();
    app.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));
    app.tele.conn_stats.inc_s3_output_bytes(64);
    app.tele.http_stats.current_s3_requests.inc("PutObject");
    for status in [200, 503, 499] {
        app.tele.http_stats.update_stats("GetObject", &ResponseStats::new(status, Duration::from_millis(10)));
    }
    init_metrics(app);
    let body = String::from_utf8(metrics_legacy_scrape().unwrap()).unwrap();
    for series in [
        "s3_tx_bytes_total 64",
        "s3_requests_current{api=\"putobject\"} 1",
        "s3_requests_total{api=\"getobject\"} 3",
        "s3_errors_total{api=\"getobject\"} 1",
        "s3_canceled_total{api=\"getobject\"} 1",
    ] {
        assert!(body.lines().any(|line| line == series), "{series} was absent");
    }
}
