use crate::prelude::*;
use s3lite_ctx::Ctx;
use futures::future::BoxFuture;

/// Tells, under the object lock, whether the version still lives in the set.
pub type RestorePlacedFn = Arc<dyn Fn(Ctx) -> BoxFuture<'static, Result<()>> + Send + Sync>;
