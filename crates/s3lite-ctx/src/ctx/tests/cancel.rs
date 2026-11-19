use crate::{Ctx, CtxError};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[test]
fn background_is_live() {
    let ctx = Ctx::background();
    assert!(!ctx.is_cancelled());
    assert_eq!(ctx.err(), None);
    assert!(ctx.cause().is_none());
    assert!(ctx.deadline().is_none());
}

#[test]
fn cancel_reaches_children_not_parents() {
    let parent = Ctx::background();
    let child = parent.child();
    let grandchild = child.child();
    child.cancel();
    assert!(grandchild.is_cancelled());
    assert_eq!(grandchild.err(), Some(CtxError::Canceled));
    assert!(!parent.is_cancelled());
}

#[test]
fn parent_cancel_reaches_children() {
    let parent = Ctx::background();
    let child = parent.child();
    parent.cancel();
    assert_eq!(child.err(), Some(CtxError::Canceled));
}

#[test]
fn clones_share_state() {
    let ctx = Ctx::background();
    let other = ctx.clone();
    other.cancel();
    assert!(ctx.is_cancelled());
}

#[test]
fn cause_is_kept_and_shared() {
    let ctx = Ctx::background();
    let child = ctx.child();
    ctx.cancel_with_cause(Some(anyhow::anyhow!("resync stopped")));
    ctx.cancel();
    for context in [&ctx, &child] {
        let cause = context.cause().expect("cause");
        assert_eq!(cause.to_string(), "resync stopped");
    }
}

#[test]
fn cause_downcasts_to_the_supplied_error() {
    #[derive(Debug, thiserror::Error)]
    #[error("custom")]
    struct Custom;
    let ctx = Ctx::background();
    ctx.cancel_with_cause(Some(anyhow::Error::new(Custom)));
    assert!(ctx.cause().expect("cause").is::<Custom>());
}

#[test]
fn plain_cancel_has_the_reason_as_cause() {
    let ctx = Ctx::background();
    ctx.cancel();
    assert_eq!(ctx.cause().expect("cause").to_string(), "context canceled");
}

#[test]
fn token_bridge_both_ways() {
    let token = CancellationToken::new();
    let ctx = Ctx::from(&token);
    let back = ctx.to_token();
    token.cancel();
    assert!(ctx.is_cancelled());
    assert!(back.is_cancelled());
    assert_eq!(ctx.err(), Some(CtxError::Canceled));
    let owned = Ctx::from(CancellationToken::new());
    assert!(!owned.is_cancelled());
    let by_reference = CancellationToken::from(&owned);
    let by_value: CancellationToken = owned.clone().into();
    owned.cancel();
    assert!(by_reference.is_cancelled() && by_value.is_cancelled());
}

#[test]
fn default_is_a_live_background_and_debug_names_the_state() {
    let ctx = Ctx::default();
    assert_eq!(ctx.err(), None);
    assert_eq!(format!("{ctx:?}"), "Ctx { err: None, deadline: None }");
    ctx.cancel();
    assert_eq!(format!("{ctx:?}"), "Ctx { err: Some(Canceled), deadline: None }");
}

#[test]
fn a_shared_cause_prints_and_chains_like_the_original() {
    let shared = super::super::SharedCause(Arc::new(anyhow::anyhow!("disk gone").context("heal stopped")));
    assert_eq!(shared.to_string(), "heal stopped");
    let debug = format!("{shared:?}");
    assert!(debug.contains("heal stopped") && debug.contains("disk gone"), "{debug}");
    let source = std::error::Error::source(&shared).expect("the wrapped error is the source");
    assert_eq!(source.to_string(), "heal stopped");
}

#[tokio::test]
async fn cancelled_future_resolves() {
    let ctx = Ctx::background();
    let waiter = ctx.cancelled();
    let canceller = ctx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(10)).await;
        canceller.cancel();
    });
    tokio::time::timeout(Duration::from_secs(5), waiter)
        .await
        .expect("woken");
    tokio::time::timeout(Duration::from_secs(5), ctx.cancelled())
        .await
        .expect("already done");
}

#[test]
fn without_cancel_detaches() {
    let parent = Ctx::background().with_timeout(Duration::from_secs(60));
    let detached = parent.without_cancel();
    parent.cancel();
    assert!(!detached.is_cancelled());
    assert!(detached.deadline().is_none());
}

#[test]
fn cause_err_keeps_message_and_chain() {
    let ctx = Ctx::background();
    assert!(ctx.cause_err().is_none());
    ctx.cancel_with_cause(Some(anyhow::anyhow!("disk gone").context("heal stopped")));
    let error = ctx.cause_err().expect("cause");
    assert_eq!(error.to_string(), "heal stopped");
    assert!(error.chain().any(|link| link.to_string() == "disk gone"));
}

#[test]
fn cancel_with_no_cause_reports_the_reason() {
    let ctx = Ctx::background();
    ctx.cancel_with_cause(None);
    assert_eq!(ctx.cause().expect("cause").to_string(), "context canceled");
}
