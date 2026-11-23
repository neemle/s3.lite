use s3lite_types::cmd::ObjectInfo;
use crate::prelude::Result;
use std::sync::Arc;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use crate::cmd::object_api_interface::ObjectOptions;

// GetObjectInfoFn is the signature of GetObjectInfo function.
pub type GetObjectInfoFn = Arc<dyn Fn(Ctx, String, String, ObjectOptions) -> BoxFuture<'static, Result<ObjectInfo>> + Send + Sync>;
