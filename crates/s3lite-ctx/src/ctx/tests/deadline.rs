use crate::node::Node;
use crate::{Ctx, CtxError};
use std::time::Duration;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

#[tokio::test(start_paused = true)]
async fn timeout_ends_the_context() {
    let ctx = Ctx::background().with_timeout(Duration::from_millis(30));
    assert!(!ctx.is_cancelled());
    ctx.cancelled().await;
    assert_eq!(ctx.err(), Some(CtxError::DeadlineExceeded));
    assert_eq!(ctx.cause().expect("cause").to_string(), "context deadline exceeded");
}

#[test]
fn past_deadline_is_done_at_once() {
    let ctx = Ctx::background().with_deadline(Instant::now());
    assert_eq!(ctx.err(), Some(CtxError::DeadlineExceeded));
}

#[test]
fn timeout_works_without_a_runtime() {
    let ctx = Ctx::background().with_timeout(Duration::from_millis(20));
    let started = std::time::Instant::now();
    while !ctx.token().is_cancelled() {
        assert!(started.elapsed() < Duration::from_secs(10), "the timer thread never fired");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(ctx.err(), Some(CtxError::DeadlineExceeded));
}

#[tokio::test(start_paused = true)]
async fn child_deadline_never_exceeds_the_parent() {
    let parent = Ctx::background().with_timeout(Duration::from_millis(40));
    let child = parent.with_timeout(Duration::from_secs(3600));
    assert_eq!(child.deadline(), parent.deadline());
    child.cancelled().await;
    assert_eq!(child.err(), Some(CtxError::DeadlineExceeded));
}

#[tokio::test(start_paused = true)]
async fn an_earlier_child_deadline_wins_over_the_parent() {
    let parent = Ctx::background().with_timeout(Duration::from_secs(3600));
    let child = parent.with_timeout(Duration::from_millis(40));
    assert!(child.deadline() < parent.deadline());
    child.cancelled().await;
    assert_eq!(child.err(), Some(CtxError::DeadlineExceeded));
    assert_eq!(parent.err(), None);
}

#[tokio::test(start_paused = true)]
async fn cancel_before_the_deadline_wins() {
    let ctx = Ctx::background().with_timeout(Duration::from_millis(40));
    ctx.cancel();
    tokio::time::advance(Duration::from_secs(1)).await;
    assert_eq!(ctx.err(), Some(CtxError::Canceled));
}

#[test]
fn a_passed_deadline_is_seen_before_the_timer_fires() {
    let mut node = Node::new(true);
    node.deadline = Some(Instant::now() - Duration::from_millis(1));
    let ctx = Ctx::background().derive(node, CancellationToken::new());
    assert!(!ctx.token().is_cancelled());
    assert_eq!(ctx.err(), Some(CtxError::DeadlineExceeded));
    assert!(ctx.token().is_cancelled(), "noticing the deadline also cancels the token");
    assert_eq!(ctx.err(), Some(CtxError::DeadlineExceeded));
}
