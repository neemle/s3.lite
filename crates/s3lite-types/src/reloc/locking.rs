//! Locking vocabulary of the ports layer (relocation step R12): the lock context handed out by a namespace lock and the
//! variadic-objects adapter of `NewNSLock`. Pure data and a conversion trait, no lock implementation.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use s3lite_gostd::vendor::context::{self, Context};
use std::sync::Arc;

/// Go's variadic `objects ...string`: accepts `&str`, `&String`, `&[&str]`, `&Vec<String>`, ...
pub trait NsObjects {
    fn ns_objects(&self) -> Vec<String>;
}
impl NsObjects for str {
    fn ns_objects(&self) -> Vec<String> {
        vec![self.to_string()]
    }
}
impl NsObjects for String {
    fn ns_objects(&self) -> Vec<String> {
        vec![self.clone()]
    }
}
impl<T: AsRef<str>> NsObjects for [T] {
    fn ns_objects(&self) -> Vec<String> {
        self.iter().map(|s| s.as_ref().to_string()).collect()
    }
}
impl<T: AsRef<str>> NsObjects for Vec<T> {
    fn ns_objects(&self) -> Vec<String> {
        self.iter().map(|s| s.as_ref().to_string()).collect()
    }
}
impl<T: AsRef<str>, const N: usize> NsObjects for [T; N] {
    fn ns_objects(&self) -> Vec<String> {
        self.iter().map(|s| s.as_ref().to_string()).collect()
    }
}
impl<T: NsObjects + ?Sized> NsObjects for &T {
    fn ns_objects(&self) -> Vec<String> {
        (**self).ns_objects()
    }
}

/// LockContext lock context holds the lock backed context and canceler for the context.
#[derive(Clone)]
pub struct LockContext {
    pub ctx: Context,
    pub cancel: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Default for LockContext {
    fn default() -> Self {
        LockContext { ctx: context::Background(), cancel: None }
    }
}

impl LockContext {
    /// Context returns lock context
    pub fn Context(&self) -> Context {
        self.ctx.clone()
    }

    /// Cancel function calls cancel() function
    pub fn Cancel(&self) {
        if let Some(cancel) = &self.cancel {
            cancel();
        }
    }
}
