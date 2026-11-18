use crate::timer::poll_until;
use crate::{Ctx, CtxError};
use std::time::Duration;
use tokio::time::Instant;

#[test]
fn the_polling_thread_ends_at_once_for_a_cancelled_context() {
    let ctx = Ctx::background();
    ctx.cancel();
    poll_until(&ctx, Instant::now() + Duration::from_secs(3600));
    assert_eq!(ctx.err(), Some(CtxError::Canceled));
}

#[test]
fn the_polling_thread_reports_a_passed_deadline() {
    let ctx = Ctx::background();
    poll_until(&ctx, Instant::now());
    assert_eq!(ctx.err(), Some(CtxError::DeadlineExceeded));
}

#[test]
fn the_polling_thread_sleeps_in_steps_until_the_deadline() {
    let ctx = Ctx::background();
    let started = std::time::Instant::now();
    poll_until(&ctx, Instant::now() + Duration::from_millis(120));
    assert!(started.elapsed() >= Duration::from_millis(120));
    assert_eq!(ctx.err(), Some(CtxError::DeadlineExceeded));
}
