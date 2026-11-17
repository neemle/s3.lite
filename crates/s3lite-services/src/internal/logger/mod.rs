//! Go package `internal/logger`. The facade, registry, audit and request-info core live in crate `s3lite-logger`, the
//! sinks (console, http, kafka, test) and their configuration (`config`, `help`, `legacy`, `targets`) in crate
//! `s3lite-logsink`; `s3lite_logsink::internal::logger` re-exports the core, so this one glob keeps every old path
//! (`logger::LogIf`, `logger::target::http::New`, `logger::Config`, ...) alive.
//!
//! The audit entry points of the old handlers (`AuditLog`, `AuditLogWith`, `auditDefer`) take the Go-style request and
//! response writer; they are adapters over the core's `AuditLogWith`, which reads plain header maps.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

use crate::internal::{handlers, http as xhttp, mcontext};
use crate::vendor::net_http as nh;
use s3lite_logger::internal::logger as core;
use std::collections::HashMap;

pub use s3lite_logsink::internal::logger::*;

/// s3lite-logger cannot see the HTTP layer (it sits beside it): hand it the deployment ID and server version readers
/// (called once from `bootstrap::init_all`).
pub fn install_hooks() {
    core::SetHttpHooks(core::HttpHooks {
        DeploymentID: || xhttp::GlobalDeploymentID.read().clone(),
        ServerVersion: || xhttp::GlobalSrvVersion.read().clone(),
    });
}

/// SourceIP is the client address of `r` (forwarded-for aware).
pub fn SourceIP(r: &nh::Request) -> String {
    handlers::GetSourceIP(r)
}

/// ResponseInfoOf is the response statistics recorded for `r` by the tracing middleware, if any.
pub fn ResponseInfoOf(r: &nh::Request) -> Option<core::ResponseInfo> {
    let tc = r.Context().value::<std::sync::Arc<mcontext::TraceCtxt>>()?;
    let rr = tc.ResponseRecorder.as_ref()?;
    Some(core::ResponseInfo {
        StatusCode: rr.StatusCode(),
        OutputBytes: rr.Size() as i64,
        HeaderBytes: rr.HeaderSize() as i64,
        StartTime: rr.StartTime,
        TTFB: rr.TTFB(),
    })
}

/// The Go-style header map as `http::HeaderMap` (a name or value HTTP cannot carry is left out).
pub fn header_map(h: &nh::Header) -> http::HeaderMap {
    let mut out = http::HeaderMap::new();
    for (name, values) in h.iter() {
        let Ok(name) = http::HeaderName::from_bytes(name.as_bytes()) else { continue };
        for v in values.iter().filter_map(|v| http::HeaderValue::from_bytes(v.as_bytes()).ok()) {
            out.append(name.clone(), v);
        }
    }
    out
}

/// AuditLog - logs audit logs to all audit targets; the response statistics come from the tracing middleware.
pub fn AuditLog(
    ctx: &core::Ctx,
    w: Option<&dyn nh::ResponseWriter>,
    r: Option<&nh::Request>,
    reqClaims: HashMap<String, serde_json::Value>,
    filterKeys: &[&str],
) {
    // The response statistics come from a hook: nothing asks for them while no audit target is configured.
    if core::AuditTargets().is_empty() {
        return;
    }
    AuditLogWith(ctx, w, r, (reqClaims, filterKeys), r.and_then(ResponseInfoOf));
}

/// AuditLogWith - AuditLog with the response statistics given (a handler that is not run through the response recorder
/// knows them from the reply it built).
pub fn AuditLogWith(
    ctx: &core::Ctx,
    w: Option<&dyn nh::ResponseWriter>,
    r: Option<&nh::Request>,
    claims: (HashMap<String, serde_json::Value>, &[&str]),
    response: Option<core::ResponseInfo>,
) {
    if core::AuditTargets().is_empty() {
        return;
    }
    let (Some(w), Some(r)) = (w, r) else { return core::AuditLogWith(ctx, None, claims, response) };
    let request_headers = header_map(&r.Header);
    let response_headers = header_map(&w.HeaderSnapshot().unwrap_or_default());
    let remote_host = SourceIP(r);
    let call = core::AuditCall {
        host: &r.Host,
        path: &r.URL.Path,
        raw_query: &r.URL.RawQuery,
        remote_host: &remote_host,
        content_length: r.ContentLength,
        request_headers: &request_headers,
        response_headers: &response_headers,
    };
    core::AuditLogWith(ctx, Some(&call), claims, response);
}

// AuditGuard is the Rust form of Go's `defer logger.AuditLog(ctx, w, r, claims, keys...)`.
//
// TECH DEBT (DOS-77 dirty pass): a `scopeguard::defer!` closure holding `&*w` / `&*r` keeps both borrowed for the
// whole handler body (E0502), but a Go defer captures the interface/pointer values, not a borrow. The guard therefore
// keeps lifetime-erased raw pointers to the handler's `w` and `r` (same technique as `ReqPtr` / `HandlerPtrs` in
// cmd/object_handlers). SAFETY: the guard must be a local of the handler that owns `w` and `r` (bind it with
// `let _audit = logger::auditDefer(..);`), so it is dropped before they are; nothing else touches `w`/`r` during Drop.
// The proper fix is to move the audit call into the router/middleware that owns the request and response writer.
pub struct AuditGuard {
    ctx: core::Ctx,
    w: *mut (dyn nh::ResponseWriter + 'static),
    r: *mut nh::Request,
    claims: Option<Box<dyn FnOnce(&nh::Request) -> HashMap<String, serde_json::Value> + Send>>,
    filterKeys: Vec<String>,
}
// SAFETY: see above; the pointers are only dereferenced in Drop on the handler's own task.
unsafe impl Send for AuditGuard {}
unsafe impl Sync for AuditGuard {}

impl Drop for AuditGuard {
    fn drop(&mut self) {
        // SAFETY: see the type comment; w and r outlive the guard.
        let w: &dyn nh::ResponseWriter = unsafe { &*self.w };
        let r: &nh::Request = unsafe { &*self.r };
        // claims are computed at drop time (as the former defer closure did): mustGetClaimsFromToken has no side
        // effects.
        let reqClaims = match self.claims.take() {
            Some(f) => f(r),
            None => HashMap::new(),
        };
        let keys: Vec<&str> = self.filterKeys.iter().map(std::string::String::as_str).collect();
        AuditLog(&self.ctx, Some(w), Some(r), reqClaims, &keys);
    }
}

// auditDefer - `defer logger.AuditLog(ctx, w, r, claims(r), filterKeys...)`; bind the result:
// `let _audit = auditDefer(..);`.
pub fn auditDefer<F>(
    ctx: &core::Ctx,
    w: &mut dyn nh::ResponseWriter,
    r: &mut nh::Request,
    claims: F,
    filterKeys: &[&str],
) -> AuditGuard
where
    F: FnOnce(&nh::Request) -> HashMap<String, serde_json::Value> + Send + 'static,
{
    let w: *mut (dyn nh::ResponseWriter + 'static) = unsafe {
        std::mem::transmute::<&mut dyn nh::ResponseWriter, *mut (dyn nh::ResponseWriter + 'static)>(w)
    };
    AuditGuard {
        ctx: ctx.clone(),
        w,
        r: r as *mut nh::Request,
        claims: Some(Box::new(claims)),
        filterKeys: filterKeys.iter().map(std::string::ToString::to_string).collect(),
    }
}
