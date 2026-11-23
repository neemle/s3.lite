use crate::prelude::Result;
use std::sync::Arc;
use std::time::Duration;
use arc_swap::ArcSwapOption;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

/// AsyncUpdateFn is the async flavour of updateFn: used by caches that are read from async code, so that the
/// refresh is awaited instead of being driven through a blocking bridge.
pub type AsyncUpdateFn<T> = Arc<dyn Fn() -> futures::future::BoxFuture<'static, Result<T>> + Send + Sync>;
