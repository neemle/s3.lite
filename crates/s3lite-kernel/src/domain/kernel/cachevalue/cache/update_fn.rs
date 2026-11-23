use crate::prelude::Result;
use std::sync::Arc;
use std::time::Duration;
use arc_swap::ArcSwapOption;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

/// updateFn must return an updated value.
/// (context.Context argument dropped)
pub type UpdateFn<T> = Arc<dyn Fn() -> Result<T> + Send + Sync>;
