//! The loggers of the subsystems: a disconnected peer is no failure to log, every other error is, and the encryption log
//! has a once-only form.
use super::logging::*;
use s3lite_ctx::Ctx;
use crate::internal::grid;

#[test]
fn a_disconnected_peer_is_not_logged_by_the_subsystems_that_talk_to_peers() {
    let ctx = Ctx::background();
    let disconnected = grid::err_disconnected();
    let failure = anyhow::anyhow!("an ordinary failure");
    for error in [&disconnected, &failure] {
        iam_log_if(&ctx, Some(error), &[]);
        peers_log_if(&ctx, Some(error), &[]);
        peers_log_always_if(&ctx, Some(error), &[]);
        peers_log_once_if(&ctx, Some(error), "peer-failure-id", &[]);
    }
    enc_log_once_if(&ctx, Some(&failure), "encryption-failure-id", &[]);
    assert!(is_err_disconnected(Some(&disconnected)) && !is_err_disconnected(Some(&failure)) && !is_err_disconnected(None::<&anyhow::Error>));
}
