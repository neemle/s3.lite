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
use crate::internal::grid::types::array::Array;

// ArrayOf wraps an array of Messagepack compatible objects.
pub struct ArrayOf<T: RoundTripper> {
    pub a_pool: PMutex<Vec<Vec<T>>>, // Arrays
    pub e_pool: bpool::Pool<T>,      // Elements
}

impl<T: RoundTripper> ArrayOf<T> {
// New returns a new empty Array.
    pub fn new(self: &Arc<Self>) -> Array<T> {
        Array {
            pool: self.clone(),
            val: None,
        }
    }

// NewWith returns a new Array with the provided value (not copied).
    pub fn new_with(self: &Arc<Self>, value: Vec<T>) -> Array<T> {
        Array {
            pool: self.clone(),
            val: Some(value),
        }
    }

pub(crate) fn new_a(&self, size: u32) -> Vec<T> {
        match self.a_pool.lock().pop() {
            None => Vec::with_capacity(size as usize),
            Some(mut t2) => {
                t2.clear();
                t2
            }
        }
    }

pub(crate) fn put_a(&self, mut values: Vec<T>) {
        // var zero T // nil
        for item in values.drain(..) {
            self.e_pool.put(item);
        }
        // v = v[:0]; aPool.Put(&v)
        self.a_pool.lock().push(values);
    }

pub(crate) fn new_e(&self) -> T {
        self.e_pool.get_value()
    }
}
