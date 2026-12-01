use super::*;

fn with(entries: &[(&str, &str)]) -> ObjectInfo {
    ObjectInfo { user_defined: entries.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect(), ..Default::default() }
}

#[test]
fn a_retention_is_removed_when_the_lock_keys_are_empty_or_only_the_stamp_of_the_removal_is_left() {
    let stamp = format!("{RESERVED_METADATA_PREFIX_LOWER}{OBJECT_LOCK_RETENTION_TIMESTAMP}");
    assert!(!retention_removed_at_source(&with(&[])), "an object without any lock");
    assert!(retention_removed_at_source(&with(&[(xhttp::AMZ_OBJECT_LOCK_MODE, "")])), "a mode that was emptied");
    assert!(retention_removed_at_source(&with(&[(xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "")])), "a date that was emptied");
    assert!(retention_removed_at_source(&with(&[(stamp.as_str(), "2024-01-02T03:04:05Z")])), "the stamp alone is a removal that arrived by replication");
    assert!(retention_removed_at_source(&with(&[(stamp.as_str(), "2024-01-02T03:04:05Z"), (xhttp::AMZ_OBJECT_LOCK_MODE, "")])));
    assert!(!retention_removed_at_source(&with(&[(stamp.as_str(), "2024-01-02T03:04:05Z"), (xhttp::AMZ_OBJECT_LOCK_MODE, "GOVERNANCE")])), "a retention that was set");
    assert!(!retention_removed_at_source(&with(&[(xhttp::AMZ_OBJECT_LOCK_MODE, "GOVERNANCE")])));
}

#[test]
fn the_deletes_of_a_resync_go_nowhere_without_targets_to_resync_or_without_a_pool() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let deletion = DeletedObjectReplicationInfo::default();
    queue_replicate_deletes_wrapper(&app.repl, deletion.clone(), ResyncDecision::default());
    let targets = HashMap::from([("arn:a".to_string(), ResyncTargetDecision { replicate: true, ..Default::default() }), ("arn:b".to_string(), ResyncTargetDecision::default())]);
    queue_replicate_deletes_wrapper(&app.repl, deletion, ResyncDecision { targets: Some(targets) });
}

#[test]
fn a_pool_starts_with_the_worker_counts_of_its_priority() {
    assert_eq!(workers_of_priority("fast"), (WORKER_MAX_LIMIT, MRF_WORKER_MAX_LIMIT));
    assert_eq!(workers_of_priority("slow"), (WORKER_MIN_LIMIT, MRF_WORKER_MIN_LIMIT));
    assert_eq!(workers_of_priority("auto"), (WORKER_AUTO_DEFAULT, MRF_WORKER_AUTO_DEFAULT));
    assert_eq!(capped(10, 4), 4);
    assert_eq!(capped(3, 4), 3);
    assert_eq!(capped(10, 0), 10);
}

#[test]
fn copying_metadata_keeps_unrelated_fields_and_only_allocates_to_remove_replication_status() {
    use std::borrow::Cow;

    let key = xhttp::AMZ_BUCKET_REPLICATION_STATUS;
    let mut source = HashMap::from([("Content-Type".to_string(), "text/csv".to_string())]);
    let copy = filter_replication_status_metadata(&source);
    assert!(matches!(copy, Cow::Borrowed(map) if std::ptr::eq(map, &source)));

    source.insert(key.to_string(), "COMPLETED".to_string());
    let copy = filter_replication_status_metadata(&source);
    assert!(matches!(copy, Cow::Owned(_)));
    assert_eq!(copy.len(), 1);
    assert_eq!(copy["Content-Type"], "text/csv");
    assert_eq!(source[key], "COMPLETED");
}

#[test]
fn purge_statistics_preserve_status_except_for_the_legacy_success_spelling() {
    for (purge, expected) in [
        (replication::VERSION_PURGE_COMPLETE.clone(), replication::COMPLETED.clone()),
        (replication::VERSION_PURGE_PENDING.clone(), replication::PENDING.clone()),
        (replication::VERSION_PURGE_FAILED.clone(), replication::FAILED.clone()),
        (VersionPurgeStatusType::default(), replication::StatusType::default()),
    ] {
        assert_eq!(purge_replication_status(purge), expected);
    }
}

#[tokio::test]
async fn suspended_versions_and_forwarded_requests_have_no_proxy_targets() {
    let app = Box::leak(Box::new(AppState::new()));
    let ctx = Ctx::background();
    for options in [
        ObjectOptions { version_suspended: true, ..Default::default() },
        ObjectOptions { proxy_request: true, ..Default::default() },
        ObjectOptions { proxy_header_set: true, ..Default::default() },
    ] {
        let targets = get_proxy_targets(app, &ctx, "reports", "summary.csv", &options).await;
        assert!(targets.targets.is_empty());
    }
}

#[tokio::test]
async fn a_head_without_a_proxy_target_returns_an_empty_response() {
    let app = AppState::new();
    let ctx = Ctx::background();
    for proxy_request in [false, true] {
        let options = ObjectOptions { proxy_request, ..Default::default() };
        let targets = admin_types::BucketTargets::default();
        let request = ProxyRequest { ctx: &ctx, bucket: "reports", object: "summary.csv", options: &options, targets: &targets };
        let (object, result) = proxy_head_to_replication_target(&app.repl, &request, None).await;
        assert!(object.name.is_empty());
        assert!(object.version_id.is_empty());
        assert!(!result.proxy);
        assert!(result.err.is_none());
    }
}
