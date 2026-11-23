use s3lite_urlkit::Values as url_Values;
use s3lite_urlkit::s3_escape as url_QueryEscape;
use parking_lot::Mutex as PMutex;
use s3lite_types::cmd::byte_pool::{MAX_BUFFER_SIZE, get_byte_buffer, get_byte_buffer_cap, put_byte_buffer};
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use crate::internal::bpool;
use crate::internal::grid::handlers::RoundTripper;
use crate::internal::grid::types::json::JSON;

// JSONPool is a pool for JSON objects that unmarshal into T.
pub struct JSONPool<T> {
    pub pool: PMutex<Vec<Box<T>>>, // sync.Pool
    pub empty_sz: usize,
}

impl<T: Default + Serialize + serde::de::DeserializeOwned> JSONPool<T> {
pub fn new(&self) -> Box<T> {
        let zero = T::default();
        if let Some(mut item) = self.pool.lock().pop() {
            *item = zero;
            return item;
        }
        Box::new(zero)
    }

// NewJSON returns a new JSONPool.
    // No initial value is set.
    pub fn new_json(self: &Arc<Self>) -> JSON<T> {
        
        JSON { pool: self.clone(), val: None }
    }

// NewJSONWith returns a new JSON with the provided value.
    pub fn new_json_with(self: &Arc<Self>, value: Box<T>) -> JSON<T> {
        JSON { pool: self.clone(), val: Some(value) }
    }
}
