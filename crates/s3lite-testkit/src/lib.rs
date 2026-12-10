//! Dev-only helpers shared by the s3lite crates.  Add it as
//! `s3lite-testkit = { path = "../s3lite-testkit" }` under `[dev-dependencies]` only; it must never
//! appear in a normal `[dependencies]` table (archlint --cargo rejects that).

#[cfg(feature = "site-pair")]
pub mod site_pair;
#[cfg(feature = "kafka-broker")]
pub mod kafka_broker;
#[cfg(feature = "oidc-provider")]
pub mod http_server;
#[cfg(feature = "ldap-server")]
pub mod ldap_server;
#[cfg(feature = "s3-front")]
pub use s3lite_s3_api::front as s3_front;
#[cfg(feature = "oidc-provider")]
pub mod oidc_provider;

#[cfg(feature = "scripted-http")]
pub mod scripted_http;

#[cfg(feature = "services-server")]
pub mod drive_faults;

#[cfg(feature = "services-server")]
pub mod services_server;

#[cfg(feature = "kms-faults")]
pub mod kms_faults;

// Test-support code: it lives under `tests/` like the tests, which keeps it out of the coverage of the crate.
#[cfg(feature = "services-server")]
#[path = "tests/faulty_objects.rs"]
pub mod faulty_objects;

// Test-support code, like the faulty object layer: states that crashes and failing disks leave on the drives.
#[cfg(feature = "services-server")]
#[path = "tests/drive_states.rs"]
pub mod drive_states;

// Test-support code, like the faulty object layer: a TLS server of a private authority.
#[cfg(feature = "ldap-server")]
#[path = "tests/https_endpoint.rs"]
pub mod https_endpoint;

use std::panic::{catch_unwind, AssertUnwindSafe};

/// Runs `f` and turns a panic into `Err(message)`.  Used by the panic-path tests of every crate that
/// calls user callbacks or spawns tasks (spec ef978715, directive 5).
pub fn catch_panic<R>(f: impl FnOnce() -> R) -> Result<R, String> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|payload| panic_message(payload.as_ref()))
}

/// Best-effort text of a panic payload (`&str` and `String` payloads; anything else is named).
pub fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        return (*message).to_string();
    }
    if let Some(message) = payload.downcast_ref::<String>() {
        return message.clone();
    }
    "non-string panic payload".to_string()
}

#[cfg(test)]
mod panic_helpers_tests;
