//! The legacy collectors of a node whose services are not up: they report what they can and nothing else.

use crate::cmd::AppState;
use std::collections::HashMap;
use crate::cmd::bucket_usage_metrics_prometheus;
use crate::cmd::healing_metrics_prometheus;
use crate::cmd::network_metrics_prometheus;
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
