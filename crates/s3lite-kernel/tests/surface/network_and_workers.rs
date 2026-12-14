use std::time::Duration;

use s3lite_kernel::domain::kernel::hostaddr::DnsCache;
use s3lite_kernel::domain::kernel::ids::short_uuid;
use s3lite_kernel::domain::kernel::objnames::is_single_path_segment;
use s3lite_kernel::domain::kernel::roundtrip::{RoundTripper, empty_body};
use s3lite_kernel::domain::kernel::workers;

#[test]
fn a_cache_works_without_a_reactor_and_answers_from_memory() {
    let cache = DnsCache::new(Duration::from_secs(5));
    let first = futures::executor::block_on(cache.lookup_host("localhost")).unwrap();
    assert!(first.iter().any(|address| address == "127.0.0.1" || address == "::1"), "{first:?}");
    assert_eq!(futures::executor::block_on(cache.lookup_host("localhost")).unwrap(), first);
}

#[tokio::test]
async fn a_name_that_does_not_exist_is_an_error() {
    let cache = DnsCache::new(Duration::from_secs(5));
    assert!(cache.lookup_host("no-such-host.invalid").await.is_err());
}

#[test]
fn a_lookup_that_misses_its_deadline_fails_and_a_refresh_keeps_the_known_addresses() {
    // one blocking thread: while it is held, no lookup can run and the deadline is what ends it
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().max_blocking_threads(1).build().unwrap();
    runtime.block_on(async {
        let cache = DnsCache::new(Duration::from_millis(20));
        let first = cache.lookup_host_within("localhost", Duration::from_secs(5)).await.unwrap();
        cache.refresh().await;
        let (release, held) = std::sync::mpsc::channel::<()>();
        let holder = tokio::task::spawn_blocking(move || held.recv());
        cache.refresh().await;
        assert!(cache.lookup_host("localhost.localdomain").await.is_err());
        assert_eq!(cache.lookup_host("localhost").await.unwrap(), first);
        release.send(()).unwrap();
        holder.await.unwrap().unwrap();
    });
}

#[test]
fn a_failed_lookup_without_a_reactor_is_reported() {
    let cache = DnsCache::new(Duration::from_secs(5));
    assert!(futures::executor::block_on(cache.lookup_host("no-such-host.invalid")).is_err());
}

#[test]
fn every_fresh_id_is_padded_to_the_full_length() {
    // about one id in fifty is short of a digit and has to be padded
    for _ in 0..4000 {
        assert_eq!(short_uuid().len(), 22);
    }
}

#[test]
fn one_plain_name_is_a_single_path_segment_and_a_path_is_not() {
    assert!(is_single_path_segment("report.csv"));
    for name in ["", ".", "..", "a/b", "a\\b", "a\0b"] {
        assert!(!is_single_path_segment(name), "{name:?}");
    }
}

#[tokio::test]
async fn a_request_without_an_absolute_address_is_not_sent() {
    let request = http::Request::builder().uri("/only/a/path").body(empty_body()).unwrap();
    assert!(reqwest::Client::new().round_trip_streaming(request).await.is_err());
}

#[test]
fn a_ticket_count_beyond_the_semaphore_range_is_refused() {
    let error = workers::new(i64::MAX).unwrap_err();
    assert!(error.to_string().starts_with("n must be <= "), "{error}");
}
