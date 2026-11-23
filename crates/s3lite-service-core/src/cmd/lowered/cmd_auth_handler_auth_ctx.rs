//! Items lowered out of `cmd/auth_handler/auth_ctx` so that the crates form a DAG (services split, phase A).



use crate::cmd::TeleState;
use crate::cmd::InfraState;
use crate::cmd::RuntimeState;
use crate::cmd::ReplState;
use crate::cmd::NotifyState;
use crate::cmd::BucketsState;
use crate::cmd::ConfigState;
use crate::cmd::IamState;
use crate::cmd::AppState;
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
    /// The node facts and configuration snapshots the authorization reads (DOS-106).
    pub host: crate::cmd::HostPorts<'a>,
}

impl<'a> AuthCtx<'a> {
    /// The three contexts of one state.
    pub fn of(app: &'a AppState) -> Self {
        AuthCtx { iam: &app.iam, cfg: &app.cells.cfg, buckets: &app.buckets, notify: &app.notify, repl: &app.repl, rt: &app.cells.rt, infra: &app.infra, tele: &app.tele, host: crate::cmd::HostPorts::of(app) }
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
