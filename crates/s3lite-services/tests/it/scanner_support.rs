//! The dynamic sleeper that paces the scanner and the cleanup routines.
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::dynamic_sleeper::new_dynamic_sleeper;
use s3lite_pools::HealingTrackerPersist;
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_service_core::cmd::BucketConfigUpdates;
use s3lite_service_core::cmd::hub_ports::ReplicationStatsUpdates;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use std::time::Duration;

#[tokio::test]
async fn a_sleep_is_scaled_by_the_factor_capped_by_the_maximum_and_skipped_when_tiny() {
    let sleeper = new_dynamic_sleeper(2.0, Duration::from_millis(30), true);
    let ctx = Ctx::background();
    assert_eq!(sleeper.sleep(&ctx, Duration::from_micros(10)).await, None, "too little to sleep for");
    let started = std::time::Instant::now();
    assert_eq!(sleeper.sleep(&ctx, Duration::from_millis(500)).await, Some(Duration::from_millis(30)), "the cap");
    assert!(started.elapsed() < Duration::from_millis(400));
    let uncapped = new_dynamic_sleeper(2.0, Duration::ZERO, false);
    assert_eq!(uncapped.sleep(&ctx, Duration::from_millis(5)).await, Some(Duration::from_millis(10)), "no cap when it is zero");
}

#[tokio::test]
async fn a_sleep_that_is_cancelled_reports_whether_it_had_run_out() {
    let sleeper = new_dynamic_sleeper(1.0, Duration::ZERO, true);
    let ctx = Ctx::background().child();
    let canceller = ctx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        canceller.cancel();
    });
    assert_eq!(sleeper.sleep(&ctx, Duration::from_secs(30)).await, None);
}

#[tokio::test]
async fn changing_the_factor_wakes_a_waiting_sleep_which_goes_on_with_the_new_one() {
    let sleeper = new_dynamic_sleeper(1000.0, Duration::ZERO, true);
    let ctx = Ctx::background();
    let waiting = sleeper.clone();
    let sleep = tokio::spawn(async move { waiting.sleep(&Ctx::background(), Duration::from_millis(100)).await });
    tokio::time::sleep(Duration::from_millis(50)).await;
    sleeper.update(1.0, Duration::ZERO);
    assert_eq!(sleep.await.unwrap(), Some(Duration::from_millis(100)), "the sleep starts again with the new factor");
    sleeper.update(1.0, Duration::ZERO);
    assert!(sleeper.sleep(&ctx, Duration::from_micros(1)).await.is_none(), "an update with the same values changes nothing");
}
