//! The pieces of the site replication types no other test reaches: the transfer rates by the size of the uploads and the
//! marshaling of the metrics of the peers.
use crate::cmd::*;
use std::time::Duration;

#[test]
fn the_transfer_rate_of_a_site_is_kept_by_the_size_of_the_uploads() {
    let mut status = SRStatus { xfer_rate_lrg: Some(new_xfer_stats()), xfer_rate_sml: Some(new_xfer_stats()), ..Default::default() };
    status.update_xfer_rate(MIN_LARGE_OBJ_SIZE + 1, Duration::from_secs(1));
    status.update_xfer_rate(10, Duration::from_secs(1));
    assert_eq!(status.transfer_summary().len(), 3, "the large, the small and the total");
    assert_eq!(SRStatus::default().transfer_summary().len(), 1, "a site that has not sent anything has the total only");
}

#[test]
fn the_metrics_of_the_peers_of_a_summary_are_marshaled_and_read_back() {
    let mut summary = SRMetricsSummary::default();
    summary.metrics.insert("peer-1".to_string(), SRMetric::default());
    let bytes = summary.marshal_msg(Vec::new()).unwrap();
    let mut read = SRMetricsSummary::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert!(read.metrics.contains_key("peer-1"));
}

#[test]
fn a_peer_metric_round_trips_its_endpoint_health_and_replicated_bytes() {
    let metric = SRMetric {
        deployment_id: "west".into(),
        endpoint: "west.example.test:9000".into(),
        total_downtime: Duration::from_secs(12),
        replicated_count: 3,
        replicated_size: 512,
        ..Default::default()
    };
    let bytes = metric.marshal_msg(Vec::new()).unwrap();
    let mut decoded = SRMetric::default();
    assert!(decoded.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(decoded.deployment_id, metric.deployment_id);
    assert_eq!(decoded.endpoint, metric.endpoint);
    assert_eq!(decoded.total_downtime, metric.total_downtime);
    assert_eq!((decoded.replicated_count, decoded.replicated_size), (3, 512));
}
