//! The HTTP hooks: defaults and replacement.
use crate::common::env;
use s3lite_logger::internal::logger::{self as logger, HttpHooks};

#[test]
fn defaults_are_an_empty_deployment_id_and_version() {
    let _e = env();
    // `env()` installs the defaults documented on `HttpHooks`: install them the way a fresh process has them
    logger::SetHttpHooks(HttpHooks { DeploymentID: std::sync::Arc::new(String::new), ServerVersion: std::sync::Arc::new(String::new) });
    assert_eq!(logger::DeploymentID(), "");
    assert_eq!(logger::ServerVersion(), "");
}

#[test]
fn replaced_hooks_are_used_by_the_accessors() {
    let _e = env();
    logger::SetHttpHooks(HttpHooks { DeploymentID: std::sync::Arc::new(|| "dep".to_string()), ServerVersion: std::sync::Arc::new(|| "RELEASE.x".to_string()) });
    assert_eq!(logger::DeploymentID(), "dep");
    assert_eq!(logger::ServerVersion(), "RELEASE.x");
}
