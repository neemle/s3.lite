use parking_lot::Mutex as PMutex;
use serde::Serialize;
use std::sync::Arc;
use crate::internal::grid::types::JSON;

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
