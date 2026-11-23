use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use crate::internal::auth;
use s3lite_ctx::Ctx;

// ReqField is a ReqInfo field that Go assigns in place through the shared *ReqInfo
// (`logger.GetReqInfo(ctx).BucketName = ...`). The value sits behind a lock: read it with
// get() (a copy) or read() (a guard), assign it with set().
pub struct ReqField<T>(pub(super) parking_lot::RwLock<T>);

impl<T> ReqField<T> {
pub fn new(value: T) -> Self {
        ReqField(parking_lot::RwLock::new(value))
    }

// set assigns the field.
    pub fn set(&self, value: T) {
        *self.0.write() = value;
    }

// read returns a read guard of the field.
    pub fn read(&self) -> parking_lot::RwLockReadGuard<'_, T> {
        self.0.read()
    }
}

impl<T: Clone> ReqField<T> {
// get returns a copy of the field.
    pub fn get(&self) -> T {
        self.0.read().clone()
    }
}

impl<T: Default> Default for ReqField<T> {
    fn default() -> Self {
        ReqField::new(T::default())
    }
}

impl<T: Clone> Clone for ReqField<T> {
    fn clone(&self) -> Self {
        ReqField::new(self.get())
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for ReqField<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.read().fmt(f)
    }
}

impl<T> From<T> for ReqField<T> {
    fn from(value: T) -> Self {
        ReqField::new(value)
    }
}

impl<T: serde::Serialize> serde::Serialize for ReqField<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        self.0.read().serialize(serializer)
    }
}

impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for ReqField<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        T::deserialize(deserializer).map(ReqField::new)
    }
}
