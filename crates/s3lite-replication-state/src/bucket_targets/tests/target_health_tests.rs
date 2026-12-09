use super::*;

#[test]
fn target_listing_filters_by_bucket_and_type_and_overlays_current_endpoint_health() {
    use s3lite_time::Timestamp;
    use std::time::Duration;

    let registry = target_registry_without_probes();
    let ctx = Ctx::background();
    let mut replicated = target("peer.example:9000", "catalog-copy");
    replicated.online = true;
    let mut unclassified = target("backup.example:9000", "backup-copy");
    unclassified.type_ = Default::default();
    unclassified.online = true;
    let unrelated = target("reports.example:9000", "reports-copy");
    registry.targets_map.lock().extend([
        ("catalog".into(), vec![replicated.clone(), unclassified.clone()]),
        ("reports".into(), vec![unrelated.clone()]),
    ]);
    let last_online = Timestamp::from_secs_nanos(1_700_000_010, 0);
    let downtime = Duration::from_secs(21);
    let (current, average, peak) = (Duration::from_millis(3), Duration::from_millis(4), Duration::from_millis(7));
    registry.hc.lock().insert(replicated.endpoint.clone(), EpHealth {
        online: false,
        last_online,
        offline_duration: downtime,
        latency: LatencyStat { curr: current, avg: average, peak, ..Default::default() },
        ..Default::default()
    });

    let listed = registry.list_targets(&ctx, "catalog", "replication");
    let [listed] = listed.as_slice() else { panic!("expected one replication target") };
    assert_eq!(listed.arn, replicated.arn);
    assert!(!listed.online);
    assert_eq!((listed.last_online, listed.total_downtime), (last_online, downtime));
    assert_eq!((listed.latency.curr, listed.latency.avg, listed.latency.max), (current, average, peak));

    let listed = registry.list_targets(&ctx, "catalog", "");
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[1], unclassified);
    assert_eq!(registry.list_bucket_targets(&ctx, "catalog").unwrap().targets, [replicated.clone(), unclassified]);

    let mut all: Vec<_> = registry.list_targets(&ctx, "", "replication").into_iter().map(|item| item.arn).collect();
    all.sort();
    assert_eq!(all, [replicated.arn, unrelated.arn]);
    assert!(registry.list_targets(&ctx, "catalog", "other").is_empty());
    assert!(registry.list_targets(&ctx, "missing", "").is_empty());
    let error = registry.list_bucket_targets(&ctx, "missing").unwrap_err();
    assert_eq!(error.downcast_ref::<BucketRemoteTargetNotFound>().unwrap().bucket, "missing");
}

#[test]
fn rebuilding_health_deduplicates_shared_endpoints_and_keeps_recent_observations() {
    use s3lite_time::Timestamp;
    use std::time::Duration;

    let registry = target_registry_without_probes();
    let ctx = Ctx::background();
    let mut first = target("shared.example:9000", "first-copy");
    first.secure = true;
    let mut second = target("shared.example:9000", "second-copy");
    second.secure = true;
    let fresh = target("fresh.example:9000", "new-copy");
    registry.targets_map.lock().extend([
        ("first".into(), vec![first.clone(), fresh.clone()]),
        ("second".into(), vec![second]),
    ]);
    let last_online = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let last_hc_at = Timestamp::from_secs_nanos(1_700_000_005, 0);
    let offline_duration = Duration::from_secs(5);
    let latency_peak = Duration::from_millis(11);
    registry.hc.lock().extend([
        (first.endpoint.clone(), EpHealth {
            endpoint: first.endpoint.clone(),
            last_online,
            last_hc_at,
            offline_duration,
            latency: LatencyStat { peak: latency_peak, ..Default::default() },
            ..Default::default()
        }),
        ("retired.example:9000".into(), EpHealth::default()),
    ]);

    registry.reload_health_checkers(&ctx);

    let health = registry.health_stats();
    assert_eq!(health.len(), 2);
    assert!(!health.contains_key("retired.example:9000"));
    let shared = &health[&first.endpoint];
    assert_eq!((shared.endpoint.as_str(), shared.scheme.as_str()), (first.endpoint.as_str(), "https"));
    assert_eq!((shared.last_online, shared.last_hc_at), (last_online, last_hc_at));
    assert_eq!((shared.offline_duration, shared.latency.peak), (offline_duration, latency_peak));
    let fresh_health = &health[&fresh.endpoint];
    assert_eq!(fresh_health.scheme, "http");
    assert!(fresh_health.online);
    assert_eq!(fresh_health.offline_duration, Duration::ZERO);
}

#[test]
fn deleting_or_clearing_one_bucket_removes_only_its_target_and_arn_entries() {
    let registry = target_registry_without_probes();
    let ctx = Ctx::background();
    let first = target("first.example:9000", "first-copy");
    let second = target("second.example:9000", "second-copy");
    let retained = target("reports.example:9000", "reports-copy");
    registry.targets_map.lock().extend([
        ("first".into(), vec![first.clone()]),
        ("second".into(), vec![second.clone()]),
        ("reports".into(), vec![retained.clone()]),
    ]);
    for item in [&first, &second, &retained] {
        registry.arn_remotes_map.lock().insert(item.arn.clone(), ArnTarget::default());
    }

    registry.delete("missing");
    assert_eq!(registry.arn_remotes_map.lock().len(), 3);
    registry.delete("first");
    registry.update_all_targets("second", None);

    assert!(registry.list_targets(&ctx, "first", "").is_empty());
    assert!(registry.list_targets(&ctx, "second", "").is_empty());
    assert_eq!(registry.list_targets(&ctx, "", ""), [retained.clone()]);
    let arns = registry.arn_remotes_map.lock();
    assert_eq!(arns.len(), 1);
    assert!(arns.contains_key(&retained.arn));
}

#[tokio::test]
async fn a_new_target_with_an_unrecognized_type_is_refused_before_registration() {
    let registry = target_registry_without_probes();
    let ctx = Ctx::background();
    let mut unrecognized = target("peer.example:9000", "catalog-copy");
    unrecognized.type_ = Default::default();

    let error = registry.set_target(&ctx, "catalog", &unrecognized, false).await.unwrap_err();

    assert_eq!(error.downcast_ref::<BucketRemoteArnTypeInvalid>().unwrap().bucket, "catalog");
    assert!(registry.targets_map.lock().is_empty());
    assert!(registry.arn_remotes_map.lock().is_empty());
}

#[tokio::test]
async fn an_invalid_health_endpoint_emits_an_offline_report_and_closes_the_stream() {
    let client = HealthClient::new().unwrap();
    let ctx = Ctx::background();
    let malformed = admin_types::ServerProperties { endpoint: "[bad-ipv6".into(), ..Default::default() };

    let mut reports = client.alive(&ctx.to_token(), vec![malformed]);
    let report = reports.recv().await.expect("the malformed target has a report");

    assert!(!report.online);
    assert!(report.error.unwrap().is::<url::ParseError>());
    assert!(reports.recv().await.is_none());
    assert!(client.alive(&ctx.to_token(), Vec::new()).recv().await.is_none());
}

#[tokio::test]
async fn refreshing_invalid_target_health_does_not_cancel_the_callers_context() {
    let registry = target_registry_without_probes();
    let ctx = Ctx::background().child();
    let endpoint = "[bad-ipv6";
    registry.hc.lock().insert(endpoint.into(), EpHealth {
        endpoint: endpoint.into(), online: true, ..Default::default()
    });

    registry.check_endpoints(&ctx).await;

    let health = registry.health_stats();
    assert_eq!(health.len(), 1);
    let report = health.values().next().unwrap();
    assert!(!report.online);
    assert_ne!(report.last_hc_at, s3lite_time::Timestamp::default());
    assert!(!ctx.is_cancelled());
}
