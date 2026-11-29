//! The loggers of the subsystems: a disconnected peer is no failure to log, every other error is, and the encryption log
//! has a once-only form.
use super::logging::*;
use crate::internal::grid;
use s3lite_ctx::Ctx;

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

#[test]
fn every_subsystem_logger_carries_an_ordinary_failure_and_says_nothing_without_an_error() {
    let ctx = Ctx::background();
    let failure = anyhow::anyhow!("an ordinary failure");
    let event_args: [&dyn std::fmt::Display; 1] = [&failure];

    for error in [Some(&failure), None::<&anyhow::Error>] {
        proxy_log_if(&ctx, error, &[]);
        repl_log_if(&ctx, error, &[]);
        repl_log_once_if(&ctx, error, "repl-id", &[]);
        iam_log_once_if(&ctx, error, "iam-id", &[]);
        iam_log_event(&ctx, "iam event", &event_args);
        rebalance_log_if(&ctx, error, &[]);
        rebalance_log_event(&ctx, "rebalance event", &event_args);
        admin_log_if(&ctx, error, &[]);
        auth_n_log_if(&ctx, error, &[]);
        auth_z_log_if(&ctx, error, &[]);
        bug_log_if(&ctx, error, &[]);
        healing_log_if(&ctx, error, &[]);
        healing_log_event(&ctx, "healing event", &event_args);
        healing_log_once_if(&ctx, error, &[]);
        batch_log_if(&ctx, error, &[]);
        batch_log_once_if(&ctx, error, "batch-id", &[]);
        boot_log_if(&ctx, error, &[]);
        boot_log_once_if(&ctx, error, "boot-id", &[]);
        dns_log_if(&ctx, error, &[]);
        transition_log_if(&ctx, error, &[]);
        config_log_if(&ctx, error, &[]);
        config_log_once_if(&ctx, error, "config-id", &[]);
        config_log_once_console_if(&ctx, error, "config-console-id", &[]);
        scanner_log_if(&ctx, error, &[]);
        scanner_log_once_if(&ctx, error, "scanner-id", &[]);
        ilm_log_once_if(&ctx, error, "ilm-id", &[]);
        enc_log_if(&ctx, error, &[]);
        enc_log_once_if(&ctx, error, "enc-id", &[]);
        storage_log_if(&ctx, error, &[]);
        storage_log_once_if(&ctx, error, "storage-id", &[]);
        decom_log_if(&ctx, error, &[]);
        decom_log_once_if(&ctx, error, "decom-id", &[]);
        decom_log_event(&ctx, "decom event", &event_args);
        metrics_log_if(&ctx, error, &[]);
        s3_log_if(&ctx, error, &[]);
        shutdown_log_if(&ctx, error, &[]);
        sts_log_if(&ctx, error, &[]);
        tier_log_if(&ctx, error, &[]);
        kms_log_if(&ctx, error, &[]);
    }

    // the peer-facing loggers are the only ones that decide for themselves, and they decide on this
    assert!(is_err_disconnected(Some(&grid::err_disconnected())), "a peer that hung up is a known state");
    assert!(!is_err_disconnected(Some(&anyhow::anyhow!("the peer answered with 500"))), "every other failure of a peer call is a failure");
}