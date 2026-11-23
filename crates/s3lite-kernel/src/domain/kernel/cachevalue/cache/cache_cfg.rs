use crate::prelude::Result;
use std::sync::Arc;
use std::time::Duration;
use arc_swap::ArcSwapOption;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use crate::domain::kernel::cachevalue::cache::opts::Opts;
use crate::domain::kernel::cachevalue::cache::update_fn::UpdateFn;
use crate::domain::kernel::cachevalue::cache::async_update_fn::AsyncUpdateFn;

pub(super) struct CacheCfg<T> {
    /// updateFn must return an updated value.
    /// If an error is returned the cached value is not set.
    /// Only one caller will call this function at any time, others will be blocking.
    /// The returned value can no longer be modified once returned.
    /// Should be set before calling Get().
    pub(super) update_fn: Option<UpdateFn<T>>,

    /// asyncUpdateFn, when set (InitOnceAsync), is used by GetAsync; the sync Get falls back to blocking on it.
    pub(super) async_update_fn: Option<AsyncUpdateFn<T>>,

    /// ttl for a cached value.
    pub(super) ttl: Duration,

    pub(super) opts: Opts,
}
