//! Go package `internal/logger`. The facade, registry, audit and request-info core live in crate `s3lite-logger`
//! (re-exported here under the old paths); the sinks and their configuration (`config`, `help`, `legacy`, `targets`,
//! `target::{console,http,kafka,testlogger}`) are still modules of this crate until `s3lite-logsink` takes them.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub use s3lite_logger::internal::logger::*;
pub mod message {
    pub use s3lite_logger::internal::logger::message::*;
}
pub mod target;
mod config;
pub use config::*;
mod help;
pub use help::*;
mod legacy;
pub use legacy::*;
mod targets;
pub use targets::*;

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
