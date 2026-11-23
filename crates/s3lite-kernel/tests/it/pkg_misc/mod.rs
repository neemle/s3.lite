//! pkg::os, pkg::sync::errgroup, internal::init, internal::net, dynamic timeouts.

mod errgroup_dynamic;
mod dynamic_timeout;
mod fut;
mod blocking;
mod async_fn;

use fut::{Fut};
use blocking::{Blocking};
use async_fn::{AsyncFn};
