//! Go package `internal/logger`. The facade, registry, audit and request-info core live in crate `s3lite-logger`, the
//! sinks (console, http, kafka, test) and their configuration (`config`, `help`, `legacy`, `targets`) in crate
//! `s3lite-logsink`; `s3lite_logsink::internal::logger` re-exports the core, so this one glob keeps every old path
//! (`logger::LogIf`, `logger::target::http::New`, `logger::Config`, ...) alive.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub use s3lite_logsink::internal::logger::*;

/// s3lite-logger cannot see the HTTP layer (it sits beside it): hand it the deployment ID, source IP and response
/// statistics readers (called once from `bootstrap::init_all`).
pub fn install_hooks() {
    use crate::internal::{handlers, http as xhttp, mcontext};
    s3lite_logger::internal::logger::SetHttpHooks(s3lite_logger::internal::logger::HttpHooks {
        DeploymentID: || xhttp::GlobalDeploymentID.read().clone(),
        ServerVersion: || xhttp::GlobalSrvVersion.read().clone(),
        SourceIP: handlers::GetSourceIP,
        Response: |r| {
            let tc = r.Context().Value::<std::sync::Arc<mcontext::TraceCtxt>>(&mcontext::ContextTraceKey)?;
            let rr = tc.ResponseRecorder.as_ref()?;
            Some(s3lite_logger::internal::logger::ResponseInfo {
                StatusCode: rr.StatusCode(),
                OutputBytes: rr.Size() as i64,
                HeaderBytes: rr.HeaderSize() as i64,
                StartTime: rr.StartTime,
                TTFB: rr.TTFB(),
            })
        },
    });
}
