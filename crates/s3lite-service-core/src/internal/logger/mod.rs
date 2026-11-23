//! Go package `internal/logger`. The facade, registry, audit and request-info core live in crate `s3lite-logger`, the
//! sinks (console, http, kafka, test) and their configuration (`config`, `help`, `legacy`, `targets`) in crate
//! `s3lite-logsink`; `s3lite_logsink::internal::logger` re-exports the core, so this one glob keeps every old path
//! (`logger::LogIf`, `logger::target::http::New`, `logger::Config`, ...) alive.
//!
//! The audit entry points (`AuditLog`, `AuditLogWith`) take the request head and the response headers of the call; they are
//! adapters over the core's `AuditLogWith`.
#![warn(unused_must_use)]

use crate::cmd::HostPorts;
use crate::cmd::ReqHead;
use crate::internal::handlers;
use s3lite_logger::internal::logger as core;
use std::collections::HashMap;

pub use s3lite_logsink::internal::logger::*;

/// s3lite-logger cannot see the HTTP layer (it sits beside it): hand it the deployment ID and server version readers
/// (called once from `bootstrap::init_all`): the deployment ID is read from the runtime state of the process, the
/// version is the build's.
pub fn install_hooks(runtime: HostPorts<'static>) {
    core::set_http_hooks(core::HttpHooks {
        deployment_id: std::sync::Arc::new(move || runtime.node.deployment_id()),
        server_version: std::sync::Arc::new(|| crate::cmd::VERSION.to_string()),
    });
}

/// AuditLog - logs the audit entry of the context (a task that has no request: the entry the context carries) to all audit
/// targets.
pub fn audit_log(ctx: &core::Ctx) {
    if core::audit_targets().is_empty() {
        return;
    }
    core::audit_log_with(ctx, None, (HashMap::new(), &[]), None);
}

/// The request of a finished call and the headers of its response, as the audit entry reads them.
pub type Exchange<'a> = (&'a ReqHead, &'a ::http::HeaderMap);

/// AuditLogWith - logs the audit entry of a finished call to all audit targets: the request and the response headers (none
/// for a task that has no request), the claims of the caller with the keys to leave out, and the response statistics the
/// handler knows from the reply it built.
pub fn audit_log_with(
    ctx: &core::Ctx,
    exchange: Option<Exchange<'_>>,
    claims: (HashMap<String, serde_json::Value>, &[&str]),
    response: Option<core::ResponseInfo>,
) {
    if core::audit_targets().is_empty() {
        return;
    }
    let Some((head, response_headers)) = exchange else { return core::audit_log_with(ctx, None, claims, response) };
    let remote_host = handlers::get_source_ip(&head.source());
    let call = core::AuditCall {
        host: &head.host,
        path: &head.url.path,
        raw_query: &head.url.raw_query,
        remote_host: &remote_host,
        content_length: head.content_length,
        request_headers: &head.headers,
        response_headers,
    };
    core::audit_log_with(ctx, Some(&call), claims, response);
}
