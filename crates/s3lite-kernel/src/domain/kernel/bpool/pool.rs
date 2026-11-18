//! PORT OF go-src/internal/bpool/pool.go (45 lines)
#![warn(unused_must_use)]

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// Pool is a single type sync.Pool with a few extra properties:
/// If New is not set Get may return the zero value of T.
pub struct Pool<T> {
    pub new: Option<Box<dyn Fn() -> T + Send + Sync>>,
    // p sync.Pool
    pub items: parking_lot::Mutex<Vec<T>>,
}

impl<T> Default for Pool<T> {
    fn default() -> Self {
        Pool { new: None, items: parking_lot::Mutex::new(Vec::new()) }
    }
}

impl<T: Default> Pool<T> {
    /// Get will retuen a new T
    pub fn get_value(&self) -> T {
        let item = self.items.lock().pop();
        if let Some(item) = item {
            return item;
        }
        self.new.as_ref().map_or_else(T::default, |new| new())
    }

    /// Put a used T.
    pub fn put(&self, item: T) {
        self.items.lock().push(item);
    }
}
