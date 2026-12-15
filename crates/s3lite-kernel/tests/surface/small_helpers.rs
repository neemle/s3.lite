//! The bucket entries the listings skip, the slash path helpers and the dynamic sleeper of the background jobs.
use s3lite_kernel::domain::kernel::bucketname::{is_reserved_or_invalid_bucket, is_sys_meta_bucket, is_sys_reserved_bucket};
use s3lite_kernel::domain::kernel::dynamic_sleeper::new_dynamic_sleeper;
use s3lite_kernel::domain::kernel::pathjoin::{get_key_separator, path_join, paths_join_prefix};
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ctx::Ctx;
use std::time::Duration;

#[test]
fn a_listing_skips_the_empty_the_invalid_and_the_reserved_bucket_entries_only() {
    let dirs = SysDirs::standard();
    for strict in [false, true] {
        assert!(is_reserved_or_invalid_bucket("", strict, &dirs), "an empty entry");
        assert!(is_reserved_or_invalid_bucket("ab", strict, &dirs), "a name that is too short");
        assert!(is_reserved_or_invalid_bucket("s3lite", strict, &dirs), "the reserved bucket");
        assert!(is_reserved_or_invalid_bucket("s3lite/", strict, &dirs), "the reserved bucket with the slash of a directory entry");
        assert!(!is_reserved_or_invalid_bucket("photos", strict, &dirs));
        assert!(!is_reserved_or_invalid_bucket("photos/", strict, &dirs), "the slash of a directory entry is not part of the name");
    }
}

#[test]
fn the_system_buckets_are_the_meta_bucket_of_the_deployment_and_the_reserved_one() {
    let dirs = SysDirs::standard();
    assert!(is_sys_meta_bucket(&dirs, dirs.meta()));
    assert!(!is_sys_meta_bucket(&dirs, "photos"));
    assert!(is_sys_reserved_bucket("s3lite"));
    assert!(!is_sys_reserved_bucket("photos"));
}

#[test]
fn a_path_join_keeps_the_trailing_slash_of_the_last_element_and_prefixes_every_element() {
    assert_eq!(path_join(&["a", "", "b/", ]), "a/b/");
    assert_eq!(path_join(&["a/", "b"]), "a/b");
    assert_eq!(path_join(&[]), ".");
    assert_eq!(get_key_separator(), ":");
    assert_eq!(paths_join_prefix("p", &["a", "b/"]), vec!["p/a".to_string(), "p/b/".to_string()]);
}

#[tokio::test(start_paused = true)]
async fn the_sleeper_sleeps_the_time_of_the_work_times_the_factor_within_its_limits() {
    let sleeper = new_dynamic_sleeper(2.0, Duration::ZERO, false);
    let ctx = Ctx::background();
    assert_eq!(sleeper.sleep(&ctx, Duration::from_millis(10)).await, Some(Duration::from_millis(20)));
    assert_eq!(sleeper.sleep(&ctx, Duration::from_micros(10)).await, None, "too little to sleep");
    sleeper.update(2.0, Duration::from_millis(5));
    assert_eq!(sleeper.sleep(&ctx, Duration::from_millis(10)).await, Some(Duration::from_millis(5)), "capped by the longest sleep");
    sleeper.update(2.0, Duration::from_millis(100));
    assert_eq!(sleeper.sleep(&ctx, Duration::from_millis(10)).await, Some(Duration::from_millis(20)), "a sleep below the longest one is not cut");
    sleeper.update(2.0, Duration::from_millis(5));
    let wait = sleeper.timer(&ctx);
    assert_eq!(wait.await, None, "a timer of no work sleeps nothing");
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_sleep_yields_nothing() {
    let sleeper = new_dynamic_sleeper(1.0, Duration::ZERO, true);
    let ctx = Ctx::background().child();
    ctx.cancel();
    assert_eq!(sleeper.sleep(&ctx, Duration::from_secs(1)).await, None);
}

#[tokio::test(start_paused = true)]
async fn a_changed_factor_restarts_the_sleep_that_is_running() {
    let sleeper = new_dynamic_sleeper(1.0, Duration::ZERO, false);
    let running = {
        let sleeper = sleeper.clone();
        tokio::spawn(async move { sleeper.sleep(&Ctx::background(), Duration::from_secs(1)).await })
    };
    tokio::task::yield_now().await;
    sleeper.update(0.01, Duration::ZERO);
    assert_eq!(running.await.unwrap(), Some(Duration::from_millis(10)));
}

#[test]
fn the_bucket_a_volume_reserves_is_the_one_of_its_profile_and_not_the_root_of_the_routes() {
    use s3lite_kernel::domain::kernel::bucketname::is_reserved_bucket_of;
    use s3lite_kernel::domain::kernel::objnames::SYS_RESERVED_BUCKET;
    use s3lite_kernel::domain::kernel::vendor::Vendor;
    use crate::vendor_tests::compat_fixture;
    let (compat, _) = compat_fixture();
    let default = Vendor::default();

    assert!(is_reserved_bucket_of(&compat, compat.name()), "the original reserves its own name");
    assert!(!is_reserved_bucket_of(&compat, SYS_RESERVED_BUCKET), "a user bucket named like the route root is a bucket");
    assert!(is_reserved_bucket_of(&default, SYS_RESERVED_BUCKET));
    assert!(!is_reserved_bucket_of(&default, compat.name()));
}
