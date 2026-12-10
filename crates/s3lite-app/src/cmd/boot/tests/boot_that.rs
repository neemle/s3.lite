use crate::cmd::boot::config_init::config_init_failure;
use crate::cmd::boot::init_bucket::init_server_client;
use crate::cmd::boot::config_init::until_read_healthy;
use crate::cmd::boot::config_init::verify_system_config;
use crate::cmd::boot::config_init::set_node_names_hex;
use crate::cmd::boot::config_init::warn_default_credentials;
use crate::cmd::boot::init_bucket::warn_standard_parity;
use crate::cmd::*;
use crate::testkit::{fresh_app, Environment, TempDir};
use crate::cmd::BootError;
use crate::cmd::RootHandles;
use crate::cmd::StartArgs;
use crate::cmd::cli;
use crate::cmd::boot::*;
use s3lite_testkit::catch_panic;
use std::sync::atomic::AtomicUsize;
use s3lite_api::internal::auth;
use s3lite_api::internal::config;
use s3lite_api::prelude::*;
use std::cell::RefCell;
use std::sync::atomic::Ordering;
use sha2::{Digest, Sha256};

mod boot_warnings_and_self_tests;
mod boot_configuration_stages;
use boot_warnings_and_self_tests::{peer_endpoints};
pub(super) use boot_configuration_stages::{server_arguments, unconfigured};

#[tokio::test]
async fn canceling_distributed_verification_reports_the_startup_error() {
    const CHILD: &str = "S3LITE_APP_UNIT_TEST_QUORUM";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "cmd::boot::tests::boot_that::canceling_distributed_verification_reports_the_startup_error", "--nocapture"])
            .env(CHILD, "1")
            .output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{stdout}\n{}", String::from_utf8_lossy(&output.stderr));
        assert!(stdout.contains("1 passed"), "{stdout}");
        return;
    }
    let app = fresh_app();
    let directory = TempDir::new("verify-canceled");
    let pools = peer_endpoints(app, &directory, 4);
    init_global_grid(app, &Ctx::background(), &pools).await.unwrap();
    assert!(!app.infra.grid_start.is_cancelled(), "the test must leave peer dialing blocked");
    GLOBAL_CONTEXT.cancel();

    let error = tokio::time::timeout(Duration::from_secs(3), verify_system_config(app)).await.unwrap().unwrap_err();
    assert!(error.to_string().starts_with("Unable to start the server"), "{error:#}");
    assert!(error.to_string().contains("context canceled"), "{error:#}");
}
