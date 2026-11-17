//! AuthCtx: what authentication and authorization read (AppState design, lane 2).
//!
//! It borrows the contexts every check needs: the IAM state (IAM system, active credentials, auth plugins), the
//! reloadable configuration (site region, API config, KMS), the bucket systems (bucket policy) and what the IAM system
//! reports to (peer notification, site replication). Functions below the handlers take an `AuthCtx` instead of
//! reading the process state; `AuthCtx::global()` is the bridge for callers that do not hold one yet.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::super::*;

#[derive(Clone, Copy)]
pub struct AuthCtx<'a> {
    pub iam: &'a IamState,
    pub cfg: &'a ConfigState,
    pub buckets: &'a BucketsState,
    /// The peer fan-out the IAM system reports changes to.
    pub notify: &'a NotifyState,
    /// The site replication the IAM system forwards changes to.
    pub repl: &'a ReplState,
    /// The runtime facts (the system directory name of the deployment).
    pub rt: &'a RuntimeState,
    /// The infrastructure slots (lock timeouts of the IAM revision writes).
    pub infra: &'a InfraState,
    /// The trace bus and counters (bootstrap trace messages).
    pub tele: &'a TeleState,
}

impl<'a> AuthCtx<'a> {
    /// The three contexts of one state.
    pub fn of(app: &'a AppState) -> Self {
        AuthCtx { iam: &app.iam, cfg: &app.cfg, buckets: &app.buckets, notify: &app.notify, repl: &app.repl, rt: &app.rt, infra: &app.infra, tele: &app.tele }
    }
}

impl AuthCtx<'static> {
    /// The process-wide contexts (until the callers are converted and `app()` is removed).
    pub fn global() -> AuthCtx<'static> {
        let a = app();
        AuthCtx::of(a)
    }
}

/// The tag conditions of one authorization: the tags of the existing object and the tags carried by the request.
#[derive(Clone, Copy, Default)]
pub struct TagCtx<'a> {
    pub existing: &'a str,
    pub request: Option<&'a str>,
}

/// A bucket and an object name (one value instead of two arguments).
#[derive(Clone, Copy)]
pub struct ObjRef<'a> {
    pub bucket: &'a str,
    pub object: &'a str,
}
