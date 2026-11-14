//! PORT OF go-src/internal/once/init.go (77 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::atomic::{AtomicU32, Ordering};
use tokio_util::sync::CancellationToken;

// Inspired from Golang sync.Once but it is only marked
// initialized when the provided function returns nil.

// Init represents the structure.
// (m guards Do; ma is an async mutex so it can be held across the awaited f in DoWithContext)
#[derive(Default)]
pub struct Init {
    done: AtomicU32,
    m: parking_lot::Mutex<()>,
    ma: tokio::sync::Mutex<()>,
}

impl Init {
    // Do is similar to sync.Once.Do - makes one successful
    // call to the function. ie, it invokes the function
    // if it is not successful yet.
    pub fn Do<F: FnOnce() -> Result<()>>(&self, f: F) -> Result<()> {
        if self.done.load(Ordering::SeqCst) == 0 {
            return self.do_(f);
        }
        Ok(())
    }

    fn do_<F: FnOnce() -> Result<()>>(&self, f: F) -> Result<()> {
        let _g = self.m.lock();
        if self.done.load(Ordering::SeqCst) == 0 {
            f()?;
            // Mark as done only when f() is successful
            self.done.store(1, Ordering::SeqCst);
        }
        Ok(())
    }

    // DoWithContext is similar to Do except that it accepts a context as an argument to be passed.
    pub async fn DoWithContext<F, Fut>(&self, ctx: CancellationToken, f: F) -> Result<()>
    where
        F: FnOnce(CancellationToken) -> Fut,
        Fut: std::future::Future<Output = Result<()>>,
    {
        if self.done.load(Ordering::SeqCst) == 0 {
            return self.doWithContext(ctx, f).await;
        }
        Ok(())
    }

    async fn doWithContext<F, Fut>(&self, ctx: CancellationToken, f: F) -> Result<()>
    where
        F: FnOnce(CancellationToken) -> Fut,
        Fut: std::future::Future<Output = Result<()>>,
    {
        let _g = self.ma.lock().await;
        if self.done.load(Ordering::SeqCst) == 0 {
            f(ctx).await?;
            // Mark as done only when f() is successful
            self.done.store(1, Ordering::SeqCst);
        }
        Ok(())
    }
}
