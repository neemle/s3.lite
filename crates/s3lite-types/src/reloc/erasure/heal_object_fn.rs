use s3lite_admin_types as admin_types;
use crate::prelude::Result;
use std::sync::Arc;

// HealObjectFn closure function heals the object.
pub type HealObjectFn = Arc<dyn Fn(String, String, String, admin_types::HealScanMode) -> futures::future::BoxFuture<'static, Result<()>> + Send + Sync>;
