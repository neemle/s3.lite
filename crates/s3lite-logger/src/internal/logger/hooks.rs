//! Hooks for the two facts the logger and its sinks need from the HTTP layer, which sits beside this crate (rank R3)
//! and must not be a dependency: the deployment ID that is stamped on every entry and the server version the http sink
//! announces. The root crate installs the real readers once at start-up (`install_hooks` of the root
//! `internal::logger` facade); until then the defaults apply (empty deployment ID and version).
#![warn(unused_must_use)]
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use std::time::Duration;
use base64::Engine as _;
use crate::internal::logger::reqinfo::ReqInfoPtr as _;
use crate::internal::store::Store as _;

use std::sync::LazyLock;

/// What the audit log needs to know about the response of a request (Go `mcontext.TraceCtxt.ResponseRecorder`).
#[derive(Debug, Clone)]
pub struct ResponseInfo {
    pub status_code: u16,
    pub output_bytes: i64,
    pub header_bytes: i64,
    pub start_time: Timestamp,
    pub ttfb: Duration,
}

/// A reader of one fact of the running server (it captures the state it reads).
pub(crate) type FactReader = std::sync::Arc<dyn Fn() -> String + Send + Sync>;

/// The readers the root installs with [`SetHttpHooks`].
#[derive(Clone)]
pub struct HttpHooks {
    /// Go `xhttp.GlobalDeploymentID`.
    pub deployment_id: FactReader,
    /// Go `xhttp.GlobalSrvVersion` (sent by the http log sink).
    pub server_version: FactReader,
}

fn no_deployment_id() -> FactReader {
    std::sync::Arc::new(String::new)
}

static HOOKS: LazyLock<parking_lot::RwLock<HttpHooks>> = LazyLock::new(|| {
    parking_lot::RwLock::new(HttpHooks { deployment_id: no_deployment_id(), server_version: no_deployment_id() })
});

/// SetHttpHooks replaces both readers (called once at start-up by the root crate).
pub fn set_http_hooks(hooks: HttpHooks) {
    *HOOKS.write() = hooks;
}

/// DeploymentID is the deployment ID stamped on log and audit entries ("" before the server knows it).
pub fn deployment_id() -> String {
    let f = HOOKS.read().deployment_id.clone();
    f()
}

/// ServerVersion is the server version announced by the http log sink ("" before the server knows it).
pub fn server_version() -> String {
    let f = HOOKS.read().server_version.clone();
    f()
}
