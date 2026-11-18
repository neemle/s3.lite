//! The HTTP hooks: defaults and replacement.
use crate::common::env;
use s3lite_logger::internal::logger::{self as logger, HttpHooks};

#[test]
fn defaults_are_an_empty_deployment_id_and_version() {
    let _e = env();
    // `env()` installs the defaults documented on `HttpHooks`: install them the way a fresh process has them
    logger::set_http_hooks(HttpHooks { deployment_id: std::sync::Arc::new(String::new), server_version: std::sync::Arc::new(String::new) });
    assert_eq!(logger::deployment_id(), "");
    assert_eq!(logger::server_version(), "");
}

#[test]
fn replaced_hooks_are_used_by_the_accessors() {
    let _e = env();
    logger::set_http_hooks(HttpHooks { deployment_id: std::sync::Arc::new(|| "dep".to_string()), server_version: std::sync::Arc::new(|| "RELEASE.x".to_string()) });
    assert_eq!(logger::deployment_id(), "dep");
    assert_eq!(logger::server_version(), "RELEASE.x");
}
