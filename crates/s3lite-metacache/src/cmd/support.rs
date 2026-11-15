//! Crate-private helpers the stems used to get from sibling stems of the root `cmd` (`logging`, `common_main`,
//! `admin_handler_utils`): the two subsystem log wrappers, `contextCanceled` and the `clone_err` helper of `anyhow::Error`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use crate::vendor::errors;
use s3lite_ctx::Ctx;
use s3lite_logger::internal::logger::{self, Subsys};

pub(crate) fn bugLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    logger::SubsysLogIf(ctx, Subsys::INTERNAL, err, errKind);
}

pub(crate) fn internalLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    logger::SubsysLogIf(ctx, Subsys::INTERNAL, err, errKind);
}

/// contextCanceled returns whether a context is canceled.
pub(crate) fn contextCanceled(ctx: &Ctx) -> bool {
    ctx.is_cancelled()
}

// anyhow::Error is not Clone; Go sentinel errors are values that can be passed around freely.
pub(crate) trait CloneErr {
    fn clone_err(&self) -> Error;
}
impl CloneErr for Error {
    fn clone_err(&self) -> Error {
        errors::Shared::wrap(self)
    }
}
