//! Process-wide shutdown context: canceled when the server is requested to stop.
//!
//! Lives in the kernel (not in the services layer) so every crate that must stop its background work on shutdown
//! can observe it without depending on the composition root.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use once_cell::sync::Lazy;
use s3lite_gostd::vendor::context::{self, CancelFunc, Context};

static _globalContextPair: Lazy<(Context, CancelFunc)> = Lazy::new(|| context::WithCancel(&context::Background()));

/// Context that is canceled when the server is requested to shut down (see [`cancelGlobalContext`]).
pub static GlobalContext: Lazy<Context> = Lazy::new(|| _globalContextPair.0.clone());

/// Signals server shutdown to every holder of [`GlobalContext`].
pub fn cancelGlobalContext() {
    (_globalContextPair.1)()
}
