//! Subsystem-parameterised log entry points (R7 of the W3 relocation list).
//!
//! Go's `cmd/logging.go` has one five-line wrapper per log subsystem (`storageLogIf`, `bootLogOnceIf`, ...). Crates that
//! sit below the root `cmd` module cannot import those wrappers, so the subsystem becomes a parameter here:
//! `SubsysLogIf(ctx, Subsys::STORAGE, err, kinds)`. The `Subsys` constants are the single list of subsystem names (they
//! become the `SYSTEM.<subsystem>` API name of an entry and the grouping key of `LogOnceIf`); the root crate's wrappers
//! delegate to these functions, so a name is spelled in exactly one place.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::{AsLogErr, LogAlwaysIf, LogIf, LogOnceIf};
use crate::vendor::context::Context;

/// The name of a log subsystem. A newtype over the Go string so that a message cannot be passed by mistake.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Subsys(pub &'static str);

impl Subsys {
    pub const ADMIN: Subsys = Subsys("admin");
    pub const AUTHN: Subsys = Subsys("authN");
    pub const AUTHZ: Subsys = Subsys("authZ");
    pub const BATCH: Subsys = Subsys("batch");
    pub const BOOTSTRAP: Subsys = Subsys("bootstrap");
    pub const CONFIG: Subsys = Subsys("config");
    pub const DECOM: Subsys = Subsys("decom");
    pub const DNS: Subsys = Subsys("dns");
    pub const ENCRYPTION: Subsys = Subsys("encryption");
    pub const ETCD: Subsys = Subsys("etcd");
    pub const HEALING: Subsys = Subsys("healing");
    pub const IAM: Subsys = Subsys("iam");
    pub const ILM: Subsys = Subsys("ilm");
    pub const INTERNAL: Subsys = Subsys("internal");
    pub const KMS: Subsys = Subsys("kms");
    pub const METRICS: Subsys = Subsys("metrics");
    pub const PEERS: Subsys = Subsys("peers");
    pub const PROXY: Subsys = Subsys("proxy");
    pub const REBALANCE: Subsys = Subsys("rebalance");
    pub const REPLICATION: Subsys = Subsys("replication");
    pub const S3: Subsys = Subsys("s3");
    pub const SCANNER: Subsys = Subsys("scanner");
    pub const SFTP: Subsys = Subsys("sftp");
    pub const SHUTDOWN: Subsys = Subsys("shutdown");
    pub const STORAGE: Subsys = Subsys("storage");
    pub const STS: Subsys = Subsys("sts");
    pub const TIER: Subsys = Subsys("tier");
    pub const TRANSITION: Subsys = Subsys("transition");

    /// The subsystem name as it appears in log entries.
    pub fn as_str(&self) -> &'static str {
        self.0
    }
}

/// `LogIf` for the subsystem `subsys`: logs `err` unless it is `None` or an ignored error.
pub fn SubsysLogIf(ctx: &Context, subsys: Subsys, err: impl AsLogErr, errKind: &[&str]) {
    LogIf(ctx, subsys.0, err, errKind);
}

/// `LogAlwaysIf` for the subsystem `subsys`: logs every `Some` error, also the ones `LogIf` ignores.
pub fn SubsysLogAlwaysIf(ctx: &Context, subsys: Subsys, err: impl AsLogErr, errKind: &[&str]) {
    LogAlwaysIf(ctx, subsys.0, err, errKind);
}

/// `LogOnceIf` for the subsystem `subsys`: like [`SubsysLogIf`], once per `(id, error)` pair.
pub fn SubsysLogOnceIf(ctx: &Context, subsys: Subsys, err: impl AsLogErr, id: &str, errKind: &[&str]) {
    LogOnceIf(ctx, subsys.0, err, id, errKind);
}
