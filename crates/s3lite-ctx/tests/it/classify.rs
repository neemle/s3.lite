use anyhow::anyhow;
use s3lite_ctx::{is_canceled, is_deadline_exceeded, Ctx, CtxError};

#[test]
fn typed_errors_are_classified() {
    let canceled = anyhow::Error::new(CtxError::Canceled);
    let late = anyhow::Error::new(CtxError::DeadlineExceeded);
    assert!(is_canceled(&canceled) && !is_deadline_exceeded(&canceled));
    assert!(is_deadline_exceeded(&late) && !is_canceled(&late));
}

#[test]
fn wrapped_errors_are_classified() {
    let wrapped = anyhow::Error::new(CtxError::Canceled).context("read part 3");
    assert!(is_canceled(&wrapped));
}

#[test]
fn peer_text_is_classified() {
    assert!(is_canceled(&anyhow!("context canceled")));
    assert!(is_deadline_exceeded(&anyhow!("context deadline exceeded")));
    assert!(!is_canceled(&anyhow!("disk not found")));
}

#[test]
fn ctx_err_converts_into_anyhow() {
    let ctx = Ctx::background();
    ctx.cancel();
    let err: anyhow::Error = ctx.err().expect("done").into();
    assert!(is_canceled(&err));
}
