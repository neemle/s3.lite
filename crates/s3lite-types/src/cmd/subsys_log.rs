//! The four subsystem log wrappers the type stems call (`cmd::logging` of the root has the same names for the rest of the
//! server); each is one `SubsysLogIf` / `SubsysLogOnceIf` call of s3lite-logger (R7). Crate-private.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_gostd::vendor::context::Context;
use s3lite_logger::internal::logger::{self, Subsys};

pub(crate) fn storageLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    logger::SubsysLogIf(ctx, Subsys::STORAGE, err, errKind);
}

pub(crate) fn internalLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    logger::SubsysLogIf(ctx, Subsys::INTERNAL, err, errKind);
}

pub(crate) fn encLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    logger::SubsysLogIf(ctx, Subsys::ENCRYPTION, err, errKind);
}

pub(crate) fn bootLogOnceIf(ctx: &Context, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    logger::SubsysLogOnceIf(ctx, Subsys::BOOTSTRAP, err, id, errKind);
}
