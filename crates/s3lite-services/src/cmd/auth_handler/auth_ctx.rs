//! AuthCtx: what authentication and authorization read (AppState design, lane 2).
//!
//! It borrows the two contexts every check needs, the IAM state (IAM system, active credentials, auth plugins) and the
//! reloadable configuration (site region, API config, KMS). Functions below the handlers take an `AuthCtx` instead of
//! reading the process state; `AuthCtx::global()` is the bridge for callers that do not hold one yet.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::super::*;

#[derive(Clone, Copy)]
pub struct AuthCtx<'a> {
    pub iam: &'a IamState,
    pub cfg: &'a ConfigState,
}

impl<'a> AuthCtx<'a> {
    pub fn new(iam: &'a IamState, cfg: &'a ConfigState) -> Self {
        AuthCtx { iam, cfg }
    }
}

impl AuthCtx<'static> {
    /// The process-wide contexts (until the callers are converted and `app()` is removed).
    pub fn global() -> AuthCtx<'static> {
        let a = app();
        AuthCtx { iam: &a.iam, cfg: &a.cfg }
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
