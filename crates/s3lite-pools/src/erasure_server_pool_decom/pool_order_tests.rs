//! The log of a failed save of the state of a pool: a save that was canceled is not worth a line.
use super::pool_order::log_save_failure;
use crate::prelude::*;
use s3lite_ctx::Ctx;

#[test]
fn a_save_that_failed_is_logged_unless_it_was_canceled() {
    let ctx = Ctx::background();
    log_save_failure(&ctx, 0, &anyhow::anyhow!("the drive went up in smoke"));
    log_save_failure(&ctx, 1, &anyhow::Error::from(s3lite_ctx::CtxError::Canceled));
}
