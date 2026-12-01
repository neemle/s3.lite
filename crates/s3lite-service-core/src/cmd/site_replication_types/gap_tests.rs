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

fn at(seconds: i64) -> s3lite_time::Timestamp {
    s3lite_time::Timestamp::from_secs_nanos(seconds, 0)
}

#[test]
fn replicated_expiry_replaces_noncurrent_expiry_but_preserves_local_tiering() {
    use crate::internal::bucket::lifecycle::Lifecycle;
    use base64::Engine as _;

    let stored = BucketMetadata {
        lifecycle_config_xml: br#"<LifecycleConfiguration>
          <Rule><ID>shared</ID><Status>Enabled</Status><Filter><Prefix>archive/</Prefix></Filter>
            <NoncurrentVersionExpiration><NoncurrentDays>70</NoncurrentDays></NoncurrentVersionExpiration>
            <NoncurrentVersionTransition><NoncurrentDays>10</NoncurrentDays><StorageClass>COLD</StorageClass></NoncurrentVersionTransition>
          </Rule>
          <Rule><ID>local-tier</ID><Status>Enabled</Status><Filter><Prefix>tier/</Prefix></Filter>
            <NoncurrentVersionExpiration><NoncurrentDays>90</NoncurrentDays></NoncurrentVersionExpiration>
            <NoncurrentVersionTransition><NoncurrentDays>20</NoncurrentDays><StorageClass>COLD</StorageClass></NoncurrentVersionTransition>
          </Rule>
          <Rule><ID>old</ID><Status>Enabled</Status><Filter><Prefix>old/</Prefix></Filter>
            <Expiration><Days>3</Days></Expiration>
          </Rule>
        </LifecycleConfiguration>"#.to_vec(),
        ..Default::default()
    };
    let incoming = base64::engine::general_purpose::STANDARD.encode(br#"<LifecycleConfiguration>
      <Rule><ID>shared</ID><Status>Enabled</Status><Filter><Prefix>archive-v2/</Prefix></Filter>
        <NoncurrentVersionExpiration><NoncurrentDays>45</NoncurrentDays></NoncurrentVersionExpiration>
      </Rule>
      <Rule><ID>new</ID><Status>Enabled</Status><Filter><Prefix>temp/</Prefix></Filter>
        <Expiration><Days>6</Days></Expiration>
      </Rule>
    </LifecycleConfiguration>"#);
    let time = at(1_700_000_000);
    let merged = merge_expiry_with_lc_config("photos", &stored, Some(&incoming), time).unwrap();
    let xml = std::str::from_utf8(&merged).unwrap();
    assert!(xml.contains("<ExpiryUpdatedAt>2023-11-14T22:13:20Z</ExpiryUpdatedAt>"));
    let lifecycle = Lifecycle::unmarshal_xml_bytes(&merged).unwrap();
    let rules = rules_by_id(&lifecycle);
    assert_eq!(rules.len(), 3);
    assert_eq!(rules["shared"].get_prefix(), "archive-v2/");
    assert_eq!(rules["shared"].noncurrent_version_expiration.noncurrent_days.0, 45);
    assert_eq!(rules["shared"].noncurrent_version_transition.noncurrent_days.0, 10);
    assert_eq!(rules["shared"].noncurrent_version_transition.storage_class, "COLD");
    assert!(rules["local-tier"].noncurrent_version_expiration.is_null());
    assert_eq!(rules["local-tier"].noncurrent_version_transition.noncurrent_days.0, 20);
    assert_eq!(rules["new"].expiration.days.0, 6);
    assert!(!rules.contains_key("old"));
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
fn peer_bucket_versioning_keeps_an_existing_revision_or_uses_the_creation_revision() {
    let mut created = BucketMetadata { created: at(500), ..Default::default() };
    enable_peer_bucket_versioning(&mut created, false).unwrap();
    assert_eq!(created.versioning_config_xml, *ENABLED_BUCKET_VERSIONING_CONFIG);
    assert_eq!(created.versioning_config_updated_at, at(500));

    let mut stamped = BucketMetadata {
        created: at(500),
        versioning_config_updated_at: at(800),
        ..Default::default()
    };
    enable_peer_bucket_versioning(&mut stamped, true).unwrap();
    assert_eq!(stamped.versioning_config_xml, *ENABLED_BUCKET_VERSIONING_CONFIG);
    assert_eq!(stamped.versioning_config_updated_at, at(800));

    let current = stamped.versioning_config_xml.clone();
    enable_peer_bucket_versioning(&mut stamped, true).unwrap();
    assert_eq!(stamped.versioning_config_xml, current);
    assert_eq!(stamped.versioning_config_updated_at, at(800));
}

#[test]
fn site_resync_status_counts_bucket_results_and_keeps_terminal_state() {
    use std::collections::HashMap;

    let buckets = |a, b| HashMap::from([("photos".to_string(), a), ("archive".to_string(), b)]);
    assert_eq!(site_resync_status(RESYNC_STARTED, &HashMap::new()), RESYNC_COMPLETED);
    assert_eq!(site_resync_status(RESYNC_STARTED, &buckets(RESYNC_COMPLETED, RESYNC_COMPLETED)), RESYNC_COMPLETED);
    assert_eq!(site_resync_status(RESYNC_STARTED, &buckets(RESYNC_COMPLETED, RESYNC_FAILED)), RESYNC_FAILED);
    assert_eq!(site_resync_status(RESYNC_STARTED, &buckets(RESYNC_FAILED, RESYNC_PENDING)), RESYNC_STARTED);
    assert_eq!(site_resync_status(RESYNC_CANCELED, &buckets(RESYNC_COMPLETED, RESYNC_COMPLETED)), RESYNC_CANCELED);
    assert_eq!(get_sr_bucket_delete_op(false).0, "NoOp");
    assert_eq!(get_sr_bucket_delete_op(true).0, "MarkDelete");
}

#[test]
fn canceled_resync_roundtrips_its_progress_and_keeps_finished_bucket_states() {
    use std::collections::HashMap;

    let original = SiteResyncStatus {
        version: 1,
        status: RESYNC_CANCELED,
        depl_id: "dep-north".into(),
        bucket_statuses: HashMap::from([
            ("pending".into(), RESYNC_PENDING),
            ("running".into(), RESYNC_STARTED),
            ("completed".into(), RESYNC_COMPLETED),
            ("failed".into(), RESYNC_FAILED),
        ]),
        tot_buckets: 4,
        target_replication_resync_status: TargetReplicationResyncStatus {
            start_time: at(100),
            last_update: at(200),
            resync_before_date: at(80),
            resync_id: "job-3".into(),
            resync_status: RESYNC_CANCELED,
            replicated_size: 1_024,
            replicated_count: 7,
            failed_size: 40,
            failed_count: 1,
            bucket: "completed".into(),
            object: "cover.jpg".into(),
            ..Default::default()
        },
    };

    let mut canceled = original.clone();
    super::bucket_sr::cancel_unfinished_buckets(&mut canceled);
    assert_eq!(original.bucket_statuses["pending"], RESYNC_PENDING);
    assert_eq!(original.bucket_statuses["running"], RESYNC_STARTED);
    assert_eq!(canceled.bucket_statuses, HashMap::from([
        ("pending".into(), RESYNC_CANCELED),
        ("running".into(), RESYNC_CANCELED),
        ("completed".into(), RESYNC_COMPLETED),
        ("failed".into(), RESYNC_FAILED),
    ]));

    let mut encoded = canceled.marshal_msg(Vec::new()).unwrap();
    encoded.extend_from_slice(&[0x2a, 0x2b]);
    let mut read = SiteResyncStatus::default();
    assert_eq!(read.unmarshal_msg(&encoded).unwrap(), &[0x2a, 0x2b]);
    assert_eq!(read.version, 1);
    assert_eq!(read.status, RESYNC_CANCELED);
    assert_eq!(read.depl_id, "dep-north");
    assert_eq!(read.tot_buckets, 4);
    assert_eq!(read.bucket_statuses, canceled.bucket_statuses);
    assert_eq!((read.start_time, read.last_update, read.resync_before_date), (at(100), at(200), at(80)));
    assert_eq!(read.resync_id, "job-3");
    assert_eq!(read.resync_status, RESYNC_CANCELED);
    assert_eq!((read.replicated_size, read.replicated_count), (1_024, 7));
    assert_eq!((read.failed_size, read.failed_count), (40, 1));
    assert_eq!((read.bucket.as_str(), read.object.as_str()), ("completed", "cover.jpg"));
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

#[test]
fn resync_reports_the_latest_checkpoint_and_only_lists_failed_buckets() {
    use parking_lot::RwLock;
    use std::collections::HashMap;

    let app = Box::leak(Box::new(AppState::new()));
    let metrics = SiteResyncMetrics {
        repl: &app.repl,
        infra: &app.infra,
        rw_mutex: RwLock::new(SiteResyncMetricsState::default()),
    };
    assert!(metrics.report("dep-b").is_none());
    assert!(metrics.status("dep-b").is_err());

    let checkpoint = SiteResyncStatus {
        status: RESYNC_FAILED,
        depl_id: "dep-b".into(),
        tot_buckets: 3,
        bucket_statuses: HashMap::from([
            ("failed".into(), RESYNC_FAILED),
            ("completed".into(), RESYNC_COMPLETED),
            ("canceled".into(), RESYNC_CANCELED),
        ]),
        target_replication_resync_status: TargetReplicationResyncStatus {
            resync_id: "checkpoint-1".into(),
            start_time: at(100),
            last_update: at(150),
            replicated_size: 128,
            replicated_count: 4,
            failed_size: 64,
            failed_count: 1,
            bucket: "failed".into(),
            object: "last.jpg".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    {
        let mut state = metrics.rw_mutex.write();
        state.peer_resync_map.insert("dep-b".into(), ResyncState { resync_id: "checkpoint-1".into(), last_saved: at(150) });
        state.resync_status.insert("checkpoint-1".into(), checkpoint);
    }
    let report = metrics.report("dep-b").unwrap();
    assert_eq!((report.start_time, report.last_update, report.collected_at), (at(100), at(150), at(150)));
    assert_eq!((report.replicated_size, report.replicated_count), (128, 4));
    assert_eq!((report.failed_size, report.failed_count), (64, 1));
    assert_eq!(report.failed_buckets, ["failed"]);
    assert_eq!(report.num_buckets, 3);
    assert_eq!((report.depl_id.as_str(), report.bucket.as_str(), report.object.as_str()), ("dep-b", "failed", "last.jpg"));
    assert_eq!(metrics.status("dep-b").unwrap().resync_id, "checkpoint-1");
}
