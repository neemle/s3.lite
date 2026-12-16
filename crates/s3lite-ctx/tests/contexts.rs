//! Contexts through their public face: what cancels them, what they inherit and what they report.

use std::error::Error as _;
use std::time::Duration;

use s3lite_ctx::{is_canceled, is_deadline_exceeded, Ctx, CtxError};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

const LONG: Duration = Duration::from_secs(3600);

#[test]
fn a_context_and_its_token_cancel_each_other_one_way() {
    let token = CancellationToken::new();
    let borrowed = Ctx::from(&token);
    let owned = Ctx::from(token.clone());
    let below = CancellationToken::from(&borrowed);
    let moved = CancellationToken::from(owned.clone());
    below.cancel();
    assert!(!borrowed.is_cancelled(), "a token taken from a context does not cancel it");
    token.cancel();
    assert!(moved.is_cancelled() && owned.is_cancelled());
    assert_eq!(borrowed.err(), Some(CtxError::Canceled));
}

#[test]
fn a_context_shows_its_state() {
    let ctx = Ctx::default();
    assert_eq!(format!("{ctx:?}"), "Ctx { err: None, deadline: None }");
    ctx.cancel();
    assert_eq!(format!("{ctx:?}"), "Ctx { err: Some(Canceled), deadline: None }");
}

#[test]
fn values_and_cancellation_pass_down_but_not_past_a_cut() {
    let root = Ctx::background();
    let named = root.with_value("name");
    let child = named.with_value(7_u32).child();
    assert_eq!((child.value::<&str>(), child.value::<u32>()), (Some("name"), Some(7)));
    assert_eq!(child.value::<u64>(), None);
    let apart = child.without_cancel();
    root.cancel();
    assert_eq!(child.err(), Some(CtxError::Canceled));
    assert_eq!((apart.err(), apart.deadline()), (None, None));
    assert_eq!(apart.value::<u32>(), Some(7));
}

#[test]
fn the_cause_of_a_cancellation_is_kept_for_the_children() {
    let ctx = Ctx::background();
    let child = ctx.child();
    assert!(child.cause().is_none() && child.cause_err().is_none());
    ctx.cancel_with_cause(Some(anyhow::anyhow!("outer").context("the reason")));
    let cause = child.cause().expect("a cause");
    assert_eq!(cause.to_string(), "the reason");
    let shared = child.cause_err().expect("a cause");
    assert_eq!(shared.to_string(), "the reason");
    assert!(format!("{shared:?}").contains("outer"));
    let link: &(dyn std::error::Error + Send + Sync) = shared.as_ref();
    assert_eq!(link.source().expect("the wrapped error").to_string(), "the reason");
    // a later cancellation does not replace the first
    ctx.cancel_with_cause(None);
    assert_eq!(child.cause().expect("a cause").to_string(), "the reason");
}

#[test]
fn without_a_cause_the_reason_is_the_cause() {
    let ctx = Ctx::background();
    ctx.cancel();
    let error = ctx.cause_err().expect("a cause");
    assert!(is_canceled(&error) && !is_deadline_exceeded(&error));
    let late = anyhow::Error::new(CtxError::DeadlineExceeded).context("while reading");
    assert!(is_deadline_exceeded(&late) && !is_canceled(&late));
}

#[test]
fn a_past_deadline_ends_the_context_at_once() {
    let ctx = Ctx::background().with_deadline(Instant::now());
    assert_eq!(ctx.err(), Some(CtxError::DeadlineExceeded));
    assert!(ctx.child().deadline().is_some());
}

#[test]
fn a_child_keeps_the_earlier_deadline() {
    let parent = Ctx::background().with_timeout(LONG);
    let child = parent.with_timeout(LONG * 2);
    assert_eq!(child.deadline(), parent.deadline());
    parent.cancel();
    assert_eq!(child.err(), Some(CtxError::Canceled));
}

#[test]
fn without_a_runtime_a_thread_watches_the_deadline() {
    let ctx = Ctx::background().with_timeout(Duration::from_millis(120));
    let token = ctx.to_token();
    let give_up = std::time::Instant::now() + Duration::from_secs(20);
    while !token.is_cancelled() {
        assert!(std::time::Instant::now() < give_up, "the deadline does not fire");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(ctx.err(), Some(CtxError::DeadlineExceeded));
    // and ends when the context is cancelled first
    Ctx::background().with_timeout(LONG).cancel();
}

#[tokio::test]
async fn a_deadline_that_passed_is_seen_before_the_timer_ran() {
    let ctx = Ctx::background().with_timeout(Duration::from_millis(20));
    // the runtime has one thread and it is not given up: the timer task cannot have run
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(ctx.err(), Some(CtxError::DeadlineExceeded));
}

#[tokio::test(start_paused = true)]
async fn the_timer_of_the_runtime_ends_the_context() {
    let ctx = Ctx::background().with_timeout(LONG);
    ctx.cancelled().await;
    assert_eq!(ctx.err(), Some(CtxError::DeadlineExceeded));
}
