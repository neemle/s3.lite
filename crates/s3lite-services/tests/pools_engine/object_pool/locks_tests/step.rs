use crate::env::*;
use s3lite_services::prelude::*;
use crate::object_pool::fixture::{PoolShape, TestServer};
use s3lite_ctx::{Ctx, CtxError};

// ----------------------------------------------------------------------------- locks that follow a script

/// What one call of a scripted lock does.
#[derive(Clone, Copy)]
pub(super) enum Step {
    Grant,
    GrantAfter(u64),
    TimedOut,
    TimedOutAfter(u64),
    Refuse,
    /// The lock is lost before it is granted: its own context ends, the request is still alive.
    Lost,
    UntilCanceled,
}
