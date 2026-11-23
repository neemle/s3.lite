use crate::prelude::Result;
use std::sync::Arc;

/// updateFn must return an updated value.
/// (context.Context argument dropped)
pub type UpdateFn<T> = Arc<dyn Fn() -> Result<T> + Send + Sync>;
