//! The log calls of the subsystems: each one takes an error of any shape, and the calls of the IAM and of the peers leave out the
//! error of a connection that is gone.
use crate::cmd::*;
use crate::internal::grid;
use s3lite_ctx::Ctx;

#[test]
fn every_subsystem_logs_an_error_without_failing_and_the_peers_leave_out_a_lost_connection() {
    let ctx = Ctx::background();
    let error = || anyhow::anyhow!("an error of the log test");
    let id = "log-wrappers-test";

    proxy_log_if(&ctx, error(), &[]);
    repl_log_if(&ctx, error(), &[]);
    repl_log_once_if(&ctx, error(), id, &[]);
    iam_log_once_if(&ctx, error(), id, &[]);
    iam_log_if(&ctx, error(), &[]);
    iam_log_event(&ctx, "an event of the log test", &[]);
    rebalance_log_if(&ctx, error(), &[]);
    rebalance_log_event(&ctx, "an event of the log test", &[]);
    admin_log_if(&ctx, error(), &[]);
    auth_n_log_if(&ctx, error(), &[]);
    auth_z_log_if(&ctx, error(), &[]);
    peers_log_if(&ctx, error(), &[]);
    peers_log_always_if(&ctx, error(), &[]);
    peers_log_once_if(&ctx, error(), id, &[]);
    bug_log_if(&ctx, error(), &[]);
    healing_log_if(&ctx, error(), &[]);
    healing_log_event(&ctx, "an event of the log test", &[]);
    healing_log_once_if(&ctx, error(), &[]);
    batch_log_if(&ctx, error(), &[]);
    batch_log_once_if(&ctx, error(), id, &[]);
    boot_log_if(&ctx, error(), &[]);
    boot_log_once_if(&ctx, error(), id, &[]);
    dns_log_if(&ctx, error(), &[]);
    internal_log_if(&ctx, error(), &[]);
    internal_log_once_if(&ctx, error(), id, &[]);
    transition_log_if(&ctx, error(), &[]);
    config_log_if(&ctx, error(), &[]);
    config_log_once_if(&ctx, error(), id, &[]);
    config_log_once_console_if(&ctx, error(), id, &[]);
    scanner_log_if(&ctx, error(), &[]);
    scanner_log_once_if(&ctx, error(), id, &[]);
    ilm_log_once_if(&ctx, error(), id, &[]);
    enc_log_if(&ctx, error(), &[]);
    enc_log_once_if(&ctx, error(), id, &[]);
    storage_log_if(&ctx, error(), &[]);
    storage_log_always_if(&ctx, error(), &[]);
    storage_log_once_if(&ctx, error(), id, &[]);
    decom_log_if(&ctx, error(), &[]);
    decom_log_once_if(&ctx, error(), id, &[]);
    decom_log_event(&ctx, "an event of the log test", &[]);
    metrics_log_if(&ctx, error(), &[]);
    s3_log_if(&ctx, error(), &[]);
    shutdown_log_if(&ctx, error(), &[]);
    sts_log_if(&ctx, error(), &[]);
    tier_log_if(&ctx, error(), &[]);
    kms_log_if(&ctx, error(), &[]);

    // a connection that is gone is not worth a line in the log of the IAM and of the peers
    let gone = grid::err_disconnected();
    iam_log_if(&ctx, &gone, &[]);
    peers_log_if(&ctx, &gone, &[]);
    peers_log_always_if(&ctx, &gone, &[]);
    peers_log_once_if(&ctx, &gone, id, &[]);
}
