//! Hooks for the two facts the logger and its sinks need from the HTTP layer, which sits beside this crate (rank R3)
//! and must not be a dependency: the deployment ID that is stamped on every entry and the server version the http sink
//! announces. The root crate installs the real readers once at start-up (`install_hooks` of the root
//! `internal::logger` facade); until then the defaults apply (empty deployment ID and version).
#![allow(unused, dead_code)] #![warn(unused_must_use)]
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;

use std::sync::LazyLock;

/// What the audit log needs to know about the response of a request (Go `mcontext.TraceCtxt.ResponseRecorder`).
#[derive(Debug, Clone)]
pub struct ResponseInfo {
    pub StatusCode: u16,
    pub OutputBytes: i64,
    pub HeaderBytes: i64,
    pub StartTime: Timestamp,
    pub TTFB: Duration,
}

/// The readers the root installs with [`SetHttpHooks`].
#[derive(Clone)]
pub struct HttpHooks {
    /// Go `xhttp.GlobalDeploymentID`.
    pub DeploymentID: fn() -> String,
    /// Go `xhttp.GlobalSrvVersion` (sent by the http log sink).
    pub ServerVersion: fn() -> String,
}

fn noDeploymentID() -> String {
    String::new()
}

static hooks: LazyLock<parking_lot::RwLock<HttpHooks>> = LazyLock::new(|| {
    parking_lot::RwLock::new(HttpHooks { DeploymentID: noDeploymentID, ServerVersion: noDeploymentID })
});

/// SetHttpHooks replaces both readers (called once at start-up by the root crate).
pub fn SetHttpHooks(h: HttpHooks) {
    *hooks.write() = h;
}

/// DeploymentID is the deployment ID stamped on log and audit entries ("" before the server knows it).
pub fn DeploymentID() -> String {
    let f = hooks.read().DeploymentID;
    f()
}

/// ServerVersion is the server version announced by the http log sink ("" before the server knows it).
pub fn ServerVersion() -> String {
    let f = hooks.read().ServerVersion;
    f()
}
