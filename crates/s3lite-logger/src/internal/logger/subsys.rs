//! Subsystem-parameterised log entry points (R7 of the W3 relocation list).
//!
//! Go's `cmd/logging.go` has one five-line wrapper per log subsystem (`storageLogIf`, `bootLogOnceIf`, ...). Crates that
//! sit below the root `cmd` module cannot import those wrappers, so the subsystem becomes a parameter here:
//! `SubsysLogIf(ctx, Subsys::STORAGE, err, kinds)`. The `Subsys` constants are the single list of subsystem names (they
//! become the `SYSTEM.<subsystem>` API name of an entry and the grouping key of `LogOnceIf`); the root crate's wrappers
//! delegate to these functions, so a name is spelled in exactly one place.
#![warn(unused_must_use)]
use super::{AsLogErr, log_always_if, log_if, log_once_if};
use s3lite_ctx::Ctx;

/// The name of a log subsystem. A newtype over the Go string so that a message cannot be passed by mistake.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Subsys(pub &'static str);

impl Subsys {
    pub const BATCH: Subsys = Subsys("batch");
    pub const BOOTSTRAP: Subsys = Subsys("bootstrap");
    pub const DNS: Subsys = Subsys("dns");
    pub const ENCRYPTION: Subsys = Subsys("encryption");
    pub const ETCD: Subsys = Subsys("etcd");
    pub const IAM: Subsys = Subsys("iam");
    pub const ILM: Subsys = Subsys("ilm");
    pub const INTERNAL: Subsys = Subsys("internal");
    pub const KMS: Subsys = Subsys("kms");
    pub const METRICS: Subsys = Subsys("metrics");
    pub const S3: Subsys = Subsys("s3");
    pub const STORAGE: Subsys = Subsys("storage");
    pub const STS: Subsys = Subsys("sts");
    pub const TIER: Subsys = Subsys("tier");

    /// The subsystem name as it appears in log entries.
    pub fn as_str(&self) -> &'static str {
        self.0
    }
}

/// `LogIf` for the subsystem `subsys`: logs `err` unless it is `None` or an ignored error.
pub fn subsys_log_if(ctx: &Ctx, subsys: Subsys, error: impl AsLogErr, err_kind: &[&str]) {
    log_if(ctx, subsys.0, error, err_kind);
}

/// `LogAlwaysIf` for the subsystem `subsys`: logs every `Some` error, also the ones `LogIf` ignores.
pub fn subsys_log_always_if(ctx: &Ctx, subsys: Subsys, error: impl AsLogErr, err_kind: &[&str]) {
    log_always_if(ctx, subsys.0, error, err_kind);
}

/// `LogOnceIf` for the subsystem `subsys`: like [`SubsysLogIf`], once per `(id, error)` pair.
pub fn subsys_log_once_if(ctx: &Ctx, subsys: Subsys, error: impl AsLogErr, id: &str, err_kind: &[&str]) {
    log_once_if(ctx, subsys.0, error, id, err_kind);
}
