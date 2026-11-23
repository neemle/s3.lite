//! PORT OF go-src/internal/cachevalue/cache.go (156 lines)

#![warn(unused_must_use)]

mod opts;
mod update_fn;
mod async_update_fn;
mod cache_cfg;
mod cache;
mod fast_read;
mod cache_functions;

pub use opts::Opts;
pub use update_fn::UpdateFn;
pub use async_update_fn::AsyncUpdateFn;
pub use cache::Cache;
pub use cache_functions::{new, new_from_func};

use cache_cfg::{CacheCfg};
use fast_read::{FastRead};
use cache_functions::{now_ms};
