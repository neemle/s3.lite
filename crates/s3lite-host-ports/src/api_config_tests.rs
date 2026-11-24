//! The API configuration values as the request path reads them: an unset value answers with its default, a set one with itself,
//! and the pool of requests counts the requests in flight and is replaced only when its size changes.
use crate::api_config::{ApiConfigFields, RequestsPool};
use crate::replication_pool_opts::{LARGE_WORKER_COUNT, WORKER_MAX_LIMIT};
use s3lite_time::SignedDuration;
use std::time::Duration;

fn seconds(count: i64) -> SignedDuration {
    SignedDuration(count * 1_000_000_000)
}

#[test]
fn an_unset_value_answers_with_its_default_and_a_set_one_with_itself() {
    let unset = ApiConfigFields::default();
    assert_eq!(unset.get_list_quorum(), "strict");
    assert_eq!(unset.get_cors_allow_origins(), vec!["*".to_string()]);
    assert_eq!(unset.get_stale_uploads_cleanup_interval(), Duration::from_secs(6 * 3600));
    assert_eq!(unset.get_stale_uploads_expiry(), Duration::from_secs(24 * 3600));
    assert_eq!(unset.get_delete_cleanup_interval(), Duration::from_secs(300));
    assert_eq!(unset.get_cluster_deadline(), Duration::from_secs(10));
    assert_eq!(unset.get_object_max_versions(), i64::MAX);
    assert!(unset.get_transition_workers() >= 0);
    let replication = unset.get_replication_opts();
    assert_eq!((replication.priority.as_str(), replication.max_workers, replication.max_l_workers), ("auto", WORKER_MAX_LIMIT as i32, LARGE_WORKER_COUNT as i32));
    assert!(!unset.odirect_enabled() && !unset.permit_root_access() && !unset.is_sync_events_enabled());
    assert_eq!((unset.get_requests_pool_capacity(), unset.get_requests_pool().is_none()), (0, true));

    let set = ApiConfigFields {
        list_quorum: "optimal".to_string(),
        cors_allow_origins: vec!["https://a.example".to_string()],
        stale_uploads_cleanup_interval: seconds(7),
        stale_uploads_expiry: seconds(8),
        delete_cleanup_interval: seconds(9),
        cluster_deadline: seconds(11),
        replication_priority: "slow".to_string(),
        replication_max_workers: 3,
        replication_max_l_workers: 2,
        transition_workers: 5,
        object_max_versions: 100,
        enable_o_direct: true,
        root_access: true,
        sync_events: true,
        ..Default::default()
    };
    assert_eq!(set.get_list_quorum(), "optimal");
    assert_eq!(set.get_cors_allow_origins(), vec!["https://a.example".to_string()]);
    assert_eq!((set.get_stale_uploads_cleanup_interval(), set.get_stale_uploads_expiry(), set.get_delete_cleanup_interval()), (Duration::from_secs(7), Duration::from_secs(8), Duration::from_secs(9)));
    assert_eq!(set.get_cluster_deadline(), Duration::from_secs(11));
    let replication = set.get_replication_opts();
    assert_eq!((replication.priority.as_str(), replication.max_workers, replication.max_l_workers), ("slow", 3, 2));
    assert_eq!((set.get_transition_workers(), set.get_object_max_versions()), (5, 100));
    assert!(set.odirect_enabled() && set.permit_root_access() && set.is_sync_events_enabled());
}

#[test]
fn the_requests_pool_counts_the_requests_in_flight_and_is_replaced_only_when_its_size_changes() {
    let pool = RequestsPool::new(2);
    assert_eq!((pool.cap(), pool.len()), (2, 0));
    let _permit = pool.sem.clone().try_acquire_owned().expect("room for a request");
    assert_eq!(pool.len(), 1);

    let mut fields = ApiConfigFields::default();
    fields.resize_requests_pool(4);
    assert_eq!(fields.get_requests_pool_capacity(), 4);
    let first = fields.get_requests_pool().expect("a pool");
    fields.resize_requests_pool(4);
    assert!(std::sync::Arc::ptr_eq(&first, &fields.get_requests_pool().expect("a pool")), "the same size keeps the pool");
    fields.resize_requests_pool(8);
    assert_eq!(fields.get_requests_pool_capacity(), 8);
    assert!(!std::sync::Arc::ptr_eq(&first, &fields.get_requests_pool().expect("a pool")), "a new size makes a new pool");
}
