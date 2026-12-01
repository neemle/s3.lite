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

fn at(seconds: i64) -> s3lite_time::Timestamp {
    s3lite_time::Timestamp::from_secs_nanos(seconds, 0)
}

#[test]
fn expiry_merge_handles_absence_and_refuses_unreadable_local_or_replicated_documents() {
    use base64::Engine as _;

    let empty = BucketMetadata::default();
    assert!(merge_expiry_with_lc_config("photos", &empty, None, at(9)).unwrap().is_empty());
    let stored = BucketMetadata { lifecycle_config_xml: b"<VersioningConfiguration/>".to_vec(), ..empty };
    assert!(merge_expiry_with_lc_config("photos", &stored, None, at(9)).is_err());

    let incoming = base64::engine::general_purpose::STANDARD.encode(b"<VersioningConfiguration/>");
    assert!(merge_expiry_with_lc_config("photos", &BucketMetadata::default(), Some(&incoming), at(9)).is_err());
    assert!(merge_expiry_with_lc_config("photos", &BucketMetadata::default(), Some("not base64"), at(9)).is_err());
}

#[test]
fn peer_operation_errors_list_named_and_removed_deployments_in_id_order() {
    use std::collections::HashMap;
    use crate::admin_types::PeerInfo;

    let state = SrState {
        peers: HashMap::from([
            ("a-north".into(), PeerInfo { name: "North".into(), ..Default::default() }),
            ("z-south".into(), PeerInfo { name: "South".into(), ..Default::default() }),
        ]),
        ..Default::default()
    };
    assert!(state.to_error_from_err_map(&HashMap::new(), "sync").is_ok());
    assert!(state.to_error_from_err_map(&HashMap::from([("a-north".into(), Ok(()))]), "sync").is_ok());

    let outcomes = HashMap::from([
        ("z-south".into(), Err(anyhow::anyhow!("wait for retry"))),
        ("m-removed".into(), Ok(())),
        ("a-north".into(), Ok(())),
    ]);
    let error = state.to_error_from_err_map(&outcomes, "sync").unwrap_err();
    assert_eq!(error.to_string(), concat!(
        "Site replication error(s): \n",
        "'sync' on site North (a-north): succeeded\n",
        "'sync' on site  (m-removed): succeeded\n",
        "'sync' on site South (z-south): failed(wait for retry)",
    ));
}

#[test]
fn site_stats_wire_updates_selected_fields_without_losing_peer_progress() {
    use parking_lot::RwLock;
    use std::collections::HashMap;
    use std::sync::{Arc, atomic::{AtomicI64, Ordering}};
    use s3lite_msgp as msgp;
    use s3lite_types::reloc::replication::XferStats;

    let local_stats = |size, count, peers| SRStats {
        replica_size: Arc::new(AtomicI64::new(size)),
        replica_count: Arc::new(AtomicI64::new(count)),
        status_by_deployment: Arc::new(RwLock::new(peers)),
        moving_avg_ticker: Duration::from_secs(2),
        lock: Arc::new(RwLock::new(())),
    };
    let original = local_stats(421, 9, HashMap::from([("dep-a".into(), SRStatus {
        xfer_rate_sml: Some(XferStats { avg: 12.0, n: 2, ..Default::default() }),
        ..Default::default()
    })]));
    original.update(&ReplStat {
        completed: true,
        transfer_size: 18,
        endpoint: "peer.example.test".into(),
        secure: true,
        ..Default::default()
    }, "dep-a");

    let mut decoded = local_stats(0, 0, HashMap::new());
    let encoded = original.marshal_msg(Vec::new()).unwrap();
    assert!(decoded.unmarshal_msg(&encoded).unwrap().is_empty());
    assert_eq!(decoded.replica_size.load(Ordering::SeqCst), 421);
    assert_eq!(decoded.replica_count.load(Ordering::SeqCst), 9);
    {
        let peers = decoded.status_by_deployment.read();
        let peer = &peers["dep-a"];
        assert_eq!((peer.replicated_size, peer.replicated_count), (18, 1));
        assert_eq!(peer.endpoint, "peer.example.test");
        assert!(peer.secure);
        assert!(peer.xfer_rate_lrg.is_none());
        let small = peer.xfer_rate_sml.as_ref().unwrap();
        assert_eq!((small.avg, small.n), (12.0, 2));
    }

    let one_field = msgp::append_map_header(Vec::new(), 1);
    let one_field = msgp::append_string(one_field, "ReplicaCount");
    let one_field = msgp::append_int64(one_field, 12);
    assert!(decoded.unmarshal_msg(&one_field).unwrap().is_empty());
    assert_eq!(decoded.replica_count.load(Ordering::SeqCst), 12);
    assert_eq!(decoded.replica_size.load(Ordering::SeqCst), 421);
    assert_eq!(decoded.status_by_deployment.read()["dep-a"].replicated_size, 18);
}

#[test]
fn transfer_size_boundary_updates_the_small_and_large_trackers_independently() {
    use s3lite_types::reloc::replication::{XferStats, new_rate_measurement};

    let measured = || XferStats {
        measure: Some(new_rate_measurement(at(42))),
        ..Default::default()
    };
    let mut status = SRStatus {
        xfer_rate_lrg: Some(measured()),
        xfer_rate_sml: Some(measured()),
        ..Default::default()
    };
    status.update_xfer_rate(MIN_LARGE_OBJ_SIZE, Duration::from_secs(1));
    status.update_xfer_rate(1, Duration::from_secs(1));
    status.update_xfer_rate(MIN_LARGE_OBJ_SIZE + 1, Duration::from_secs(1));
    assert_eq!(status.xfer_rate_sml.unwrap().n, 2);
    assert_eq!(status.xfer_rate_lrg.unwrap().n, 1);
}
