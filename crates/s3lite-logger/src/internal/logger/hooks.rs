//! Hooks for the four facts the logger and its sinks need from the HTTP layer, which sits beside this crate (rank R3)
//! and must not be a dependency: the deployment ID that is stamped on every entry, the server version the http sink
//! announces, the client address of a request and the response statistics of a request (status, sizes, timings). The
//! root crate installs the real readers once at start-up (`install_hooks` of the root `internal::logger` facade); until
//! then the defaults apply (empty deployment ID and version, the request's `RemoteAddr`, no response statistics).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::domain::kernel::gotime;
use crate::vendor::net_http as http;
use once_cell::sync::Lazy;

/// What the audit log needs to know about the response of a request (Go `mcontext.TraceCtxt.ResponseRecorder`).
#[derive(Debug, Clone)]
pub struct ResponseInfo {
    pub StatusCode: u16,
    pub OutputBytes: i64,
    pub HeaderBytes: i64,
    pub StartTime: gotime::Time,
    pub TTFB: Duration,
}

/// The readers the root installs with [`SetHttpHooks`].
#[derive(Clone)]
pub struct HttpHooks {
    /// Go `xhttp.GlobalDeploymentID`.
    pub DeploymentID: fn() -> String,
    /// Go `xhttp.GlobalSrvVersion` (sent by the http log sink).
    pub ServerVersion: fn() -> String,
    /// Go `handlers.GetSourceIP(r)`.
    pub SourceIP: fn(&http::Request) -> String,
    /// The response recorder of the trace context of `r`, if the request went through the tracing middleware.
    pub Response: fn(&http::Request) -> Option<ResponseInfo>,
}

fn noDeploymentID() -> String {
    String::new()
}

fn remoteAddrSourceIP(r: &http::Request) -> String {
    r.RemoteAddr.clone()
}

fn noResponse(_r: &http::Request) -> Option<ResponseInfo> {
    None
}

static hooks: Lazy<parking_lot::RwLock<HttpHooks>> = Lazy::new(|| {
    parking_lot::RwLock::new(HttpHooks { DeploymentID: noDeploymentID, ServerVersion: noDeploymentID, SourceIP: remoteAddrSourceIP, Response: noResponse })
});

/// SetHttpHooks replaces all three readers (called once at start-up by the root crate).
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

/// SourceIP is the client address of `r` (forwarded-for aware once the root installed the real reader).
pub fn SourceIP(r: &http::Request) -> String {
    let f = hooks.read().SourceIP;
    f(r)
}

/// ResponseInfoOf is the response statistics recorded for `r`, if any.
pub fn ResponseInfoOf(r: &http::Request) -> Option<ResponseInfo> {
    let f = hooks.read().Response;
    f(r)
}
