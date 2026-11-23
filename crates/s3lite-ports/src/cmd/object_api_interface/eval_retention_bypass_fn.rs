use s3lite_types::cmd::ObjectInfo;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use futures::future::BoxFuture;

// EvalRetentionBypassFn validates input objInfo and GetObjectInfo error and returns an error if retention bypass is not allowed.
pub type EvalRetentionBypassFn = Arc<dyn Fn(ObjectInfo, Option<Error>) -> BoxFuture<'static, Result<()>> + Send + Sync>;
