//! Shared sync->async bridge for the ported Go code.
//! Go code calls blocking helpers from anywhere; in Rust `futures::executor::block_on` panics (EnterError) or
//! deadlocks when called on a tokio worker. This runs the future on the current tokio runtime via
//! `block_in_place` (multi-thread runtime) and falls back to `futures::executor::block_on` otherwise.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]

use std::future::Future;

/// Handle of the server runtime, remembered the first time `block_on` runs on a runtime thread. Sync Go-style
/// helper threads (S3 Select's jstream scanner / PReader splitter, ...) are plain `std::thread`s that carry no
/// tokio context; their blocking reads of async object readers must still run on the server runtime.
static RT_HANDLE: std::sync::OnceLock<tokio::runtime::Handle> = std::sync::OnceLock::new();

pub fn block_on<F: Future>(f: F) -> F::Output {
    match tokio::runtime::Handle::try_current() {
        Ok(h) => {
            let _ = RT_HANDLE.set(h.clone());
            if h.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread {
                tokio::task::block_in_place(|| h.block_on(f))
            } else {
                futures::executor::block_on(f)
            }
        }
        Err(_) => match RT_HANDLE.get() {
            Some(h) => h.block_on(f),
            None => futures::executor::block_on(f),
        },
    }
}
