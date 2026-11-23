use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use futures::future::BoxFuture;

/// Takes the object lock of the version and returns its release.
pub type RestoreLockFn = Arc<dyn Fn(Ctx) -> BoxFuture<'static, Result<(LockContext, Box<dyn FnOnce() + Send>)>> + Send + Sync>;
