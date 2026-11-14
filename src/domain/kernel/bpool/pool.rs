//! PORT OF go-src/internal/bpool/pool.go (45 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// Pool is a single type sync.Pool with a few extra properties:
/// If New is not set Get may return the zero value of T.
pub struct Pool<T> {
    pub New: Option<Box<dyn Fn() -> T + Send + Sync>>,
    // p sync.Pool
    pub p: parking_lot::Mutex<Vec<T>>,
}

impl<T> Default for Pool<T> {
    fn default() -> Self {
        Pool { New: None, p: parking_lot::Mutex::new(Vec::new()) }
    }
}

impl<T: Default> Pool<T> {
    /// Get will retuen a new T
    pub fn Get(&self) -> T {
        let v = self.p.lock().pop();
        if let Some(v) = v {
            return v;
        }
        match &self.New {
            None => {
                let t: T = T::default();
                t
            }
            Some(New) => New(),
        }
    }

    /// Put a used T.
    pub fn Put(&self, t: T) {
        self.p.lock().push(t);
    }
}
