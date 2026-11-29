//! The API configuration values as the request path reads them: an unset value answers with its default, a set one with itself,
//! and the pool of requests counts the requests in flight and is replaced only when its size changes.
use crate::api_config::{ApiBackgroundSettings, ApiConfigFields, ApiRequestLimits, ApiStorageSettings, RequestsPool};
use crate::replication_pool_opts::{LARGE_WORKER_COUNT, WORKER_MAX_LIMIT};
use s3lite_ports::hubs::runtime::ConfigPublisher;
use s3lite_time::SignedDuration;
use std::io;
use std::num::NonZeroUsize;
use std::time::Duration;

fn seconds(count: i64) -> SignedDuration {
    SignedDuration(count * 1_000_000_000)
}

fn seven_cpus() -> io::Result<NonZeroUsize> {
    Ok(NonZeroUsize::new(7).expect("nonzero CPU count"))
}

fn one_cpu() -> io::Result<NonZeroUsize> {
    Ok(NonZeroUsize::new(1).expect("nonzero CPU count"))
}

fn no_cpus() -> io::Result<NonZeroUsize> {
    Err(io::Error::other("CPU count unavailable"))
}

#[test]
fn transition_workers_uses_configured_value_without_reading_cpu_count() {
    assert_eq!(super::api_config::transition_workers_with(5, std::thread::available_parallelism), 5);
}

#[test]
fn transition_workers_auto_fallback_is_half_the_available_count() {
    assert_eq!(super::api_config::transition_workers_with(0, seven_cpus), 3);
    assert_eq!(super::api_config::transition_workers_with(-1, one_cpu), 0);
    assert_eq!(super::api_config::transition_workers_with(-1, no_cpus), 0);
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

#[test]
fn a_published_pool_resize_keeps_in_flight_requests_on_the_previous_pool() {
    let mut fields = ApiConfigFields::default();
    fields.resize_requests_pool(2);
    let publisher = ConfigPublisher::new(fields.clone());
    let view = publisher.view();
    let previous = view.get_requests_pool().unwrap();
    let in_flight = previous.sem.clone().try_acquire_owned().unwrap();

    fields.resize_requests_pool(1);
    publisher.publish(fields);

    let current = view.get_requests_pool().unwrap();
    assert_eq!((view.get_requests_pool_capacity(), current.len(), previous.len()), (1, 0, 1));
    let new_request = current.sem.clone().try_acquire_owned().unwrap();
    drop(in_flight);
    assert!(current.sem.try_acquire().is_err());
    assert_eq!(previous.len(), 0);
    drop(new_request);
    assert!(current.sem.try_acquire().is_ok());
}

#[test]
fn a_published_api_config_view_is_fresh_through_all_three_consumer_traits() {
    let publisher = ConfigPublisher::new(ApiConfigFields { transition_workers: 3, ..Default::default() });
    let first_view = publisher.view();
    let request_limits: &dyn ApiRequestLimits = &first_view;
    let background: &dyn ApiBackgroundSettings = &first_view;
    let storage: &dyn ApiStorageSettings = &first_view;
    assert_default_views(request_limits, background, storage);

    let mut changed = ApiConfigFields {
        cluster_deadline: seconds(23),
        list_quorum: "optimal".to_string(),
        cors_allow_origins: vec!["https://app.example".to_string()],
        stale_uploads_cleanup_interval: seconds(7),
        stale_uploads_expiry: seconds(8),
        delete_cleanup_interval: seconds(9),
        replication_priority: "slow".to_string(),
        replication_max_workers: 5,
        replication_max_l_workers: 2,
        transition_workers: 6,
        object_max_versions: 12,
        enable_o_direct: true,
        root_access: true,
        sync_events: true,
        ..Default::default()
    };
    changed.resize_requests_pool(4);
    publisher.publish(changed);

    let fresh_view = publisher.view();
    let fresh_limits: &dyn ApiRequestLimits = &fresh_view;
    let fresh_background: &dyn ApiBackgroundSettings = &fresh_view;
    let fresh_storage: &dyn ApiStorageSettings = &fresh_view;
    assert_explicit_views(fresh_limits, fresh_background, fresh_storage);

    assert_eq!(request_limits.get_cluster_deadline(), Duration::from_secs(23), "existing views observe the latest publication too");
}

fn assert_default_views(
    request_limits: &dyn ApiRequestLimits,
    background: &dyn ApiBackgroundSettings,
    storage: &dyn ApiStorageSettings,
) {
    assert_eq!(request_limits.get_requests_pool_capacity(), 0);
    assert!(request_limits.get_requests_pool().is_none());
    assert_eq!(request_limits.get_cluster_deadline(), Duration::from_secs(10));
    assert!(!request_limits.permit_root_access());
    assert_eq!(request_limits.get_cors_allow_origins(), vec!["*".to_string()]);
    assert_eq!(background.get_stale_uploads_cleanup_interval(), Duration::from_secs(6 * 3600));
    assert_eq!(background.get_stale_uploads_expiry(), Duration::from_secs(24 * 3600));
    assert_eq!(background.get_delete_cleanup_interval(), Duration::from_secs(300));
    assert_eq!(background.get_transition_workers(), 3);
    let defaults = background.get_replication_opts();
    assert_eq!((defaults.priority.as_str(), defaults.max_workers, defaults.max_l_workers), ("auto", WORKER_MAX_LIMIT as i32, LARGE_WORKER_COUNT as i32));
    assert!(!storage.odirect_enabled() && !storage.is_sync_events_enabled());
    assert_eq!(storage.get_list_quorum(), "strict");
    assert_eq!(storage.get_object_max_versions(), i64::MAX);
}

fn assert_explicit_views(
    request_limits: &dyn ApiRequestLimits,
    background: &dyn ApiBackgroundSettings,
    storage: &dyn ApiStorageSettings,
) {
    assert_eq!(request_limits.get_requests_pool_capacity(), 4);
    assert!(request_limits.get_requests_pool().is_some());
    assert_eq!(request_limits.get_cluster_deadline(), Duration::from_secs(23));
    assert!(request_limits.permit_root_access());
    assert_eq!(request_limits.get_cors_allow_origins(), vec!["https://app.example".to_string()]);
    assert_eq!(background.get_stale_uploads_cleanup_interval(), Duration::from_secs(7));
    assert_eq!(background.get_stale_uploads_expiry(), Duration::from_secs(8));
    assert_eq!(background.get_delete_cleanup_interval(), Duration::from_secs(9));
    assert_eq!(background.get_transition_workers(), 6);
    let changed_replication = background.get_replication_opts();
    assert_eq!((changed_replication.priority.as_str(), changed_replication.max_workers, changed_replication.max_l_workers), ("slow", 5, 2));
    assert!(storage.odirect_enabled() && storage.is_sync_events_enabled());
    assert_eq!(storage.get_list_quorum(), "optimal");
    assert_eq!(storage.get_object_max_versions(), 12);
}
