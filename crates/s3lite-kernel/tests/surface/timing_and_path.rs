use std::time::Duration;

use s3lite_kernel::domain::kernel::dynamic_timeouts::{DYNAMIC_TIMEOUT_LOG_SIZE, DynamicTimeout, DynamicTimeoutOpts, new_dynamic_timeout, new_dynamic_timeout_with_opts};
use s3lite_kernel::domain::kernel::{amztime, arn, dynamic_sleeper::new_dynamic_sleeper, pathx, trie::new_trie};

/// One observation made at the same moment as the others of the window.
fn observe_at_once(timeout: &DynamicTimeout, start: &std::sync::Barrier, failed: bool) {
    start.wait();
    if failed {
        timeout.log_failure();
    } else {
        timeout.log_success(Duration::from_secs(4));
    }
}

/// One full window: `failures` timeouts, then successes of `took`.
fn observe_window(timeout: &DynamicTimeout, failures: usize, took: Duration) {
    for _ in 0..failures {
        timeout.log_failure();
    }
    for _ in failures..DYNAMIC_TIMEOUT_LOG_SIZE {
        timeout.log_success(took);
    }
}

#[test]
fn simultaneous_lock_observations_are_all_counted_in_the_timeout_window() {
    use std::sync::Barrier;
    let timeout = new_dynamic_timeout(Duration::from_secs(10), Duration::from_secs(1));
    let start = Barrier::new(DYNAMIC_TIMEOUT_LOG_SIZE);
    std::thread::scope(|scope| {
        for attempt in 0..DYNAMIC_TIMEOUT_LOG_SIZE {
            let timeout = &timeout;
            let start = &start;
            scope.spawn(move || observe_at_once(timeout, start, attempt < 6));
        }
    });
    assert_eq!(timeout.timeout(), Duration::from_millis(12_500));
}
use s3lite_ctx::Ctx;
use std::io;
use std::path::PathBuf;

#[test]
fn timeouts_adapt_only_after_a_window_and_respect_the_configured_limits() {
    let timeout = new_dynamic_timeout_with_opts(DynamicTimeoutOpts {
        timeout: Duration::from_secs(8),
        minimum: Duration::from_secs(6),
        retry_interval: Duration::from_millis(40),
    });
    assert_eq!(timeout.retry_interval(), Duration::from_millis(40));
    for _ in 0..6 {
        timeout.log_failure();
    }
    for _ in 6..DYNAMIC_TIMEOUT_LOG_SIZE - 1 {
        timeout.log_success(Duration::from_secs(4));
    }
    assert_eq!(timeout.timeout(), Duration::from_secs(8));
    timeout.log_success(Duration::from_secs(4));
    assert_eq!(timeout.timeout(), Duration::from_secs(10));

    observe_window(&timeout, 2, Duration::from_secs(4));
    assert_eq!(timeout.timeout(), Duration::from_secs(10));
    observe_window(&timeout, 0, Duration::from_secs(4));
    assert_eq!(timeout.timeout(), Duration::from_millis(7500));
    observe_window(&timeout, 0, Duration::from_secs(1));
    assert_eq!(timeout.timeout(), Duration::from_secs(6));

    let slow = new_dynamic_timeout(Duration::from_secs(23 * 3600), Duration::from_secs(30));
    for _ in 0..DYNAMIC_TIMEOUT_LOG_SIZE {
        slow.log_failure();
    }
    assert_eq!(slow.timeout(), Duration::from_secs(24 * 3600));
}

#[test]
fn timeout_configuration_rejects_zero_and_clamps_an_excessive_minimum() {
    let second = Duration::from_secs(1);
    for (timeout, minimum) in [(Duration::ZERO, second), (second, Duration::ZERO)] {
        let error = std::panic::catch_unwind(|| new_dynamic_timeout(timeout, minimum)).err().expect("a zero duration is invalid");
        assert_eq!(s3lite_kernel::panics::panic_message(&*error), "newDynamicTimeout: negative or zero timeout");
    }
    let tracker = new_dynamic_timeout(second, 10 * second);
    assert_eq!(tracker.retry_interval(), Duration::ZERO);
    for _ in 0..DYNAMIC_TIMEOUT_LOG_SIZE {
        tracker.log_success(second);
    }
    assert_eq!(tracker.timeout(), second);
    for _ in 0..DYNAMIC_TIMEOUT_LOG_SIZE {
        tracker.log_success(Duration::from_millis(1));
    }
    assert_eq!(tracker.timeout(), second);
}

#[test]
fn a_rejected_sample_does_not_fill_the_window() {
    let timeout = new_dynamic_timeout(Duration::from_secs(10), Duration::from_secs(1));
    timeout.log_entry(-1);
    for _ in 1..DYNAMIC_TIMEOUT_LOG_SIZE {
        timeout.log_failure();
    }
    assert_eq!(timeout.timeout(), Duration::from_secs(10));
    timeout.log_failure();
    assert_eq!(timeout.timeout(), Duration::from_millis(12_500));
}

#[test]
fn failure_growth_respects_a_fixed_deadline_above_the_adaptive_cap() {
    let deadline = Duration::from_secs(25 * 3600);
    let timeout = new_dynamic_timeout(deadline, deadline);
    for _ in 0..DYNAMIC_TIMEOUT_LOG_SIZE {
        timeout.log_failure();
    }
    assert_eq!(timeout.timeout(), deadline);
}

#[tokio::test(start_paused = true)]
async fn a_waiting_background_job_uses_the_new_sleep_factor_and_honors_cancellation() {
    let sleeper = new_dynamic_sleeper(4.0, Duration::from_secs(3), true);
    let scan = Ctx::background();
    assert_eq!(sleeper.sleep(&scan, Duration::ZERO).await, None);
    assert_eq!(sleeper.sleep(&scan, Duration::from_secs(2)).await, Some(Duration::from_secs(3)));

    let adjusted = sleeper.sleep(&scan, Duration::from_secs(2));
    tokio::pin!(adjusted);
    assert!(futures::poll!(&mut adjusted).is_pending());
    sleeper.update(4.0, Duration::from_secs(3));
    assert!(futures::poll!(&mut adjusted).is_pending());
    sleeper.update(0.5, Duration::ZERO);
    assert_eq!(adjusted.await, Some(Duration::from_secs(1)));

    let canceled = sleeper.sleep(&scan, Duration::from_secs(2));
    tokio::pin!(canceled);
    assert!(futures::poll!(&mut canceled).is_pending());
    scan.cancel();
    assert_eq!(canceled.await, None);
}

#[test]
fn bucket_relative_paths_preserve_slash_semantics_without_consulting_the_filesystem() {
    assert_eq!(pathx::clean("/../../bucket//parts/./object/"), "/bucket/parts/object");
    assert_eq!(pathx::clean("../../delta/../archive"), "../../archive");
    assert_eq!(pathx::clean("bucket/.."), ".");
    assert_eq!(pathx::join(&["/vol", "", "/bucket", "parts", "../object"]), "/vol/bucket/object");
    assert_eq!(pathx::join(&["", ""]), "");
    assert_eq!(pathx::split("bucket/parts/"), ("bucket/parts/", ""));
    assert_eq!(pathx::dir("bucket/parts/"), "bucket/parts");
    assert_eq!(pathx::base("bucket/parts/"), "parts");
    assert_eq!(pathx::base(""), ".");
    assert_eq!(pathx::base("///"), "/");
    assert_eq!(pathx::ext("bucket.v2/parts/item.json"), ".json");
    assert_eq!(pathx::ext("bucket.v2/parts/item"), "");

    assert_eq!(pathx::rel("/vol/bucket/parts", "/vol/bucket/archive/one").unwrap(), "../archive/one");
    assert_eq!(pathx::rel("/vol/bucket/.", "/vol/bucket/").unwrap(), ".");
    let invalid = pathx::rel("/vol", "bucket").unwrap_err();
    assert_eq!(invalid.to_string(), "can't make bucket relative to /vol");
    assert!(pathx::rel("../vol", "archives/object").is_err());

    assert_eq!(pathx::abs_in("/vol/../bucket", &mut || panic!("an absolute input needs no working directory")).unwrap(), "/bucket");
    assert_eq!(pathx::abs_in("../archive", &mut || Ok(PathBuf::from("/vol/bucket"))).unwrap(), "/vol/archive");
    let missing = pathx::abs_in("archive", &mut || Err(io::Error::from(io::ErrorKind::NotFound))).unwrap_err();
    assert_eq!(missing.kind(), io::ErrorKind::NotFound);
}

#[test]
fn request_and_replication_dates_agree_on_timezone_offsets() {
    let expected = amztime::parse_text("20261201T083000Z").unwrap();
    assert_eq!(amztime::parse_text("Tue, 01 Dec 2026 10:30:00 +0200").unwrap(), expected);
    assert_eq!(amztime::parse_text("Tue, 01 Dec 2026 08:30:00 GMT").unwrap(), expected);
    assert_eq!(amztime::parse_header("Tue, 1 Dec 2026 08:30:00 GMT").unwrap(), expected);
    assert_eq!(amztime::parse_replication_ts("Tue, 01 Dec 2026 08:30:00 GMT").unwrap(), expected);
    assert_eq!(amztime::parse_replication_ts("2026-12-01T03:30:00-05:00").unwrap(), expected);
    assert!(amztime::parse_text("Tue, 31 Nov 2026 08:30:00 GMT").is_err());
    assert!(amztime::parse_header("Bad, 01 Dec 2026 08:30:00 GMT").is_err());
    assert!(amztime::parse_replication_ts("pending").is_err());
}

#[test]
fn relaxed_amazon_dates_and_strict_http_dates_use_their_own_layouts() {
    let expected = amztime::parse_text("20261201T083000Z").unwrap();
    assert_eq!(amztime::parse_text("Tue, 01 Dec 2026 08:30 GMT").unwrap(), expected);
    assert_eq!(amztime::parse_header("Tue, 01 Dec 2026 08:30 GMT").unwrap_err().to_string(), "malformed date");
    assert_eq!(amztime::parse_header("Tue, 01 Dec 2026 08:30:00 ").unwrap_err().to_string(), "malformed date");
    assert!(amztime::parse_text("Tue, 01 Dec 2026 08:30:00 ").is_err());
    assert!(amztime::parse_text("12").is_err());
}

#[test]
fn role_arns_round_trip_and_reject_unsupported_resource_fields() {
    let built = arn::new_iam_role_arn("operators/read-only", "eu-west-3").unwrap();
    let canonical = "arn:s3lite:iam:eu-west-3::role/operators/read-only";
    assert_eq!(built.to_string(), canonical);
    assert_eq!(arn::parse_text(canonical).unwrap(), built);
    assert!(arn::new_iam_role_arn("", "eu-west-3").is_err());
    for (invalid, reason) in [
        ("s3lite:iam:eu-west-3::role/archive", "string format"),
        ("urn:s3lite:iam:eu-west-3::role/archive", "string format"),
        ("arn:aws:iam:eu-west-3::role/archive", "partition"),
        ("arn:s3lite:s3:eu-west-3::role/archive", "service"),
        ("arn:s3lite:iam:eu-west-3:1234:role/archive", "account-id"),
        ("arn:s3lite:iam:eu-west-3::role", "resource does not contain"),
        ("arn:s3lite:iam:eu-west-3::policy/archive", "resource type"),
        ("arn:s3lite:iam:eu-west-3::role/", "resource ID"),
    ] {
        assert!(arn::parse_text(invalid).unwrap_err().to_string().contains(reason), "{invalid}");
    }
}

#[test]
fn prefix_index_keeps_unique_object_names_and_orders_shared_prefixes() {
    let mut keys = new_trie();
    for key in ["backup/2026/z", "backup/2025/", "backup/2026/", "backup/2026/é", "backup/2026/z"] {
        keys.insert(key);
    }
    assert_eq!(keys.size(), 4);
    assert_eq!(keys.prefix_match("backup/2026/"), ["backup/2026/", "backup/2026/z", "backup/2026/é"]);
    assert_eq!(keys.prefix_match("backup/2026/é"), ["backup/2026/é"]);
    assert!(keys.prefix_match("backup/2027/").is_empty());
    assert_eq!(keys.walk(keys.root()).len(), keys.size());
}

#[test]
fn amazon_and_http_dates_are_read_with_the_width_the_layout_prints() {
    // time.Parse takes exactly the digits its layout names. chrono reads a short field where the
    // layout prints a wide one, and every input below used to reach a timestamp anyway.
    for malformed in ["20150830T12360Z", "20150830T1236Z", "2015083T123600Z", "2015830T123600Z", "20150830123600Z", "20150830T123600"] {
        assert!(amztime::parse_text(malformed).is_err(), "{malformed:?} is not what the layout prints");
    }
    for malformed in ["Mon, 03 Aug 2015 1:36:00 GMT", "Mon, 03 Aug 2015 12:6:00 GMT", "Mon, 03 Aug 2015 12:36:0 GMT", "Mon, 03 Aug 2015 12:36:00 GMTT"] {
        assert!(amztime::parse_header(malformed).is_err(), "{malformed:?} is not what the layout prints");
        assert!(amztime::parse_replication_ts(malformed).is_err(), "{malformed:?} is not what the layout prints");
    }
    // a two digit year was read as the year 15, so an If-Unmodified-Since precondition passed for a
    // date no client means; the reference rejects the header and the precondition fails.
    assert!(amztime::parse_header("Mon, 03 Aug 15 12:36:00 GMT").is_err());
    // a zone token that is the whole text has no body left to compare, and a doubled space is not
    // the single space the layout prints, even though chrono reads both.
    assert!(amztime::parse_text("GMT").is_err());
    // the numeric zone is printed without a colon, as the reference's RFC 1123Z layout names it
    assert!(amztime::parse_text("Sun, 30 Aug 2015 12:36:00 +00:00").is_err());
    assert!(amztime::parse_header("Mon, 3  Aug 2015 12:36:00 GMT").is_err());
    assert!(amztime::parse_replication_ts("Mon, 03 Aug 15 12:36:00 GMT").is_err());

    // the shapes the layouts really print keep their answer, including the padless day of the second
    // http layout and the textual and numeric zones of the amazon layouts.
    let expected = amztime::parse_text("20150830T123600Z").unwrap();
    assert_eq!(amztime::parse_text("Sun, 30 Aug 2015 12:36:00 GMT").unwrap(), expected);
    assert_eq!(amztime::parse_text("Sun, 30 Aug 2015 12:36:00 +0000").unwrap(), expected);
    assert_eq!(amztime::parse_text("Sun, 30 Aug 2015 14:36:00 +0200").unwrap(), expected);
    assert_eq!(amztime::parse_header("Sun, 30 Aug 2015 12:36:00 GMT").unwrap(), expected);
    assert_eq!(amztime::parse_header("Sun, 3 Aug 2015 12:36:00 GMT").unwrap(), amztime::parse_header("Sun, 03 Aug 2015 12:36:00 GMT").unwrap(), "the padless day of the second http layout");
    assert_eq!(amztime::parse_replication_ts("Sun, 30 Aug 2015 12:36:00 GMT").unwrap(), expected);
    assert_eq!(amztime::parse_replication_ts("2015-08-30T12:36:00.123456789Z").unwrap().0.timestamp_subsec_nanos(), 123_456_789, "the RFC 3339 fallback keeps the nanoseconds");
}
