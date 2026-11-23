use crate::prelude::*;
use s3lite_admin_types as admin_types;
use std::sync::Arc;
use s3lite_ctx::Ctx;
use futures::future::BoxFuture;

// Heals one version of an object, where the object lives in the pool this erasure set belongs to.
pub type HealInPool = Arc<dyn Fn(Ctx, String, String, String, admin_types::HealOpts) -> BoxFuture<'static, Result<admin_types::HealResultItem>> + Send + Sync>;
