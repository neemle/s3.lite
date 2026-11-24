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
