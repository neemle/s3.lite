use super::*;

#[test]
fn operation_metrics_merge_progress_without_replacing_newer_snapshots() {
    let early = "2026-12-01T04:00:00Z";
    let late = "2026-12-01T04:01:00Z";
    let first: Metrics = serde_json::from_value(json!({
        "scanner": {
            "collected": early, "current_cycle": 17, "ongoing_buckets": 2, "cycle_complete_times": null,
            "life_time_ops": {"scan": 5}, "active": ["photos/2026"]
        },
        "batchJobs": {"collected": early, "Jobs": {"job-1": {"lastUpdate": early, "retryAttempts": 1}}},
        "siteResync": {"collected": early, "resyncStatus": "running", "failedBuckets": null}
    }))
    .unwrap();
    let second: Metrics = serde_json::from_value(json!({
        "scanner": {
            "collected": late, "current_cycle": 18, "ongoing_buckets": 3, "cycle_complete_times": [early],
            "life_time_ops": {"scan": 8}, "active": ["archive/2026"]
        },
        "batchJobs": {"collected": late, "Jobs": {"job-1": {"lastUpdate": late, "complete": true, "retryAttempts": 1}}},
        "siteResync": {"collected": late, "resyncStatus": "completed", "replicationCount": 4}
    }))
    .unwrap();
    let mut aggregate = Metrics::default();
    aggregate.merge(&first);
    aggregate.merge(&second);
    let older_jobs = first.batch_jobs.unwrap();
    aggregate.batch_jobs.as_mut().unwrap().merge(&older_jobs);
    let older_site = first.site_resync.unwrap();
    aggregate.site_resync.as_mut().unwrap().merge(&older_site);
    let scanner = aggregate.scanner.unwrap();
    assert_eq!(
        (
            scanner.current_cycle,
            scanner.ongoing_buckets,
            scanner.life_time_ops["scan"]
        ),
        (18, 3, 13)
    );
    assert_eq!(scanner.active_paths, ["archive/2026", "photos/2026"]);
    assert_eq!(
        serde_json::to_value(scanner).unwrap()["cycle_complete_times"],
        json!([early])
    );
    assert!(aggregate.batch_jobs.unwrap().jobs["job-1"].complete);
    assert_eq!(aggregate.site_resync.unwrap().replicated_count, 4);
}

#[test]
fn scanner_merging_keeps_the_longer_history_for_the_current_cycle() {
    let first = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let second = Timestamp::from_secs_nanos(1_700_000_030, 0);
    let mut newest = ScannerMetrics {
        collected_at: second,
        current_cycle: 18,
        ongoing_buckets: 3,
        ..Default::default()
    };
    assert!(serde_json::to_value(&newest).unwrap()["cycle_complete_times"].is_null());
    newest.merge(&ScannerMetrics {
        collected_at: first,
        current_cycle: 18,
        ongoing_buckets: 1,
        cycles_completed_at: vec![first],
        ..Default::default()
    });
    assert_eq!(newest.cycles_completed_at, [first]);
    newest.merge(&ScannerMetrics {
        collected_at: first,
        current_cycle: 17,
        ongoing_buckets: 2,
        cycles_completed_at: vec![first, second],
        ..Default::default()
    });
    assert_eq!(
        (newest.collected_at, newest.current_cycle, newest.ongoing_buckets),
        (second, 18, 3)
    );
    assert_eq!(newest.cycles_completed_at, [first]);
    assert!(serde_json::from_value::<ScannerMetrics>(json!({"cycle_complete_times": "2026-01-01T00:00:00Z"})).is_err());
}
