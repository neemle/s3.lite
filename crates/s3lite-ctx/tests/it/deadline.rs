use s3lite_ctx::{Ctx, CtxError, Instant};
use std::time::Duration;

#[tokio::test]
async fn timeout_ends_the_context() {
    let ctx = Ctx::background().with_timeout(Duration::from_millis(30));
    assert!(!ctx.is_cancelled());
    tokio::time::timeout(Duration::from_secs(5), ctx.cancelled())
        .await
        .expect("deadline fires");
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
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(ctx.err(), Some(CtxError::DeadlineExceeded));
}

#[tokio::test]
async fn child_deadline_never_exceeds_the_parent() {
    let parent = Ctx::background().with_timeout(Duration::from_millis(40));
    let child = parent.with_timeout(Duration::from_secs(3600));
    assert_eq!(child.deadline(), parent.deadline());
    tokio::time::timeout(Duration::from_secs(5), child.cancelled())
        .await
        .expect("parent deadline reaches the child");
    assert_eq!(child.err(), Some(CtxError::DeadlineExceeded));
}

#[tokio::test]
async fn cancel_before_the_deadline_wins() {
    let ctx = Ctx::background().with_timeout(Duration::from_millis(40));
    ctx.cancel();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(ctx.err(), Some(CtxError::Canceled));
}
