//! Subsystem-parameterised log entry points (R7 of the W3 relocation list).
//!
//! Go's `cmd/logging.go` has one five-line wrapper per log subsystem (`storageLogIf`, `bootLogOnceIf`, ...). Crates that
//! sit below the root `cmd` module cannot import those wrappers, so the subsystem becomes a parameter here:
//! `SubsysLogIf(ctx, Subsys::STORAGE, err, kinds)`. The `Subsys` constants are the single list of subsystem names (they
//! become the `SYSTEM.<subsystem>` API name of an entry and the grouping key of `LogOnceIf`); the root crate's wrappers
//! delegate to these functions, so a name is spelled in exactly one place.
#![warn(unused_must_use)]
use super::{AsLogErr, log_always_if_option, log_if_option, log_once_if_option};
use s3lite_ctx::Ctx;

/// The name of a log subsystem. A newtype over the Go string so that a message cannot be passed by mistake.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Subsys(pub &'static str);

impl Subsys {
    pub const BOOTSTRAP: Subsys = Subsys("bootstrap");
    pub const ENCRYPTION: Subsys = Subsys("encryption");
    pub const ETCD: Subsys = Subsys("etcd");
    pub const INTERNAL: Subsys = Subsys("internal");
    pub const STORAGE: Subsys = Subsys("storage");
}

/// `LogIf` for the subsystem `subsys`: logs `err` unless it is `None` or an ignored error.
pub fn subsys_log_if(ctx: &Ctx, subsys: Subsys, error: impl AsLogErr, err_kind: &[&str]) {
    log_if_option(ctx, subsys.0, error.as_log_err(), err_kind);
}

/// `LogAlwaysIf` for the subsystem `subsys`: logs every `Some` error, also the ones `LogIf` ignores.
pub fn subsys_log_always_if(ctx: &Ctx, subsys: Subsys, error: impl AsLogErr, err_kind: &[&str]) {
    log_always_if_option(ctx, subsys.0, error.as_log_err(), err_kind);
}

/// `LogOnceIf` for the subsystem `subsys`: like [`SubsysLogIf`], once per `(id, error)` pair.
pub fn subsys_log_once_if(ctx: &Ctx, subsys: Subsys, error: impl AsLogErr, id: &str, err_kind: &[&str]) {
    log_once_if_option(ctx, subsys.0, error.as_log_err(), id, err_kind);
}
