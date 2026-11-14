//! PORT OF go-src/internal/config/lambda/target/lazyinit.go (51 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::future::Future;
use std::sync::atomic::{AtomicU32, Ordering};

// Inspired from Golang sync.Once but it is only marked
// initialized when the provided function returns nil.

#[derive(Default)]
pub struct lazyInit {
    pub done: AtomicU32,
    pub m: tokio::sync::Mutex<()>,
}

impl lazyInit {
    pub async fn Do<F, Fut>(&self, f: F) -> Result<()>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<()>>,
    {
        if self.done.load(Ordering::SeqCst) == 0 {
            return self.doSlow(f).await;
        }
        Ok(())
    }

    pub async fn doSlow<F, Fut>(&self, f: F) -> Result<()>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<()>>,
    {
        let _guard = self.m.lock().await;
        if self.done.load(Ordering::SeqCst) == 0 {
            f().await?;
            // Mark as done only when f() is successful
            self.done.store(1, Ordering::SeqCst);
        }
        Ok(())
    }
}
