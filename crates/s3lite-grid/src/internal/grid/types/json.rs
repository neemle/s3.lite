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
use crate::internal::grid::types::recycler::Recycler;
use crate::internal::grid::types::bytes_msgp::{msgp_append_bytes, msgp_append_nil, msgp_read_bytes_zc, msgp_read_nil_bytes, new_json_pool};
use crate::internal::grid::types::json_pool::JSONPool;

// JSON is a wrapper around a T object that can be serialized.
// There is an internal value
pub struct JSON<T> {
    pub pool: Arc<JSONPool<T>>,
    pub val: Option<Box<T>>,
}

impl<T: Default + Serialize + serde::de::DeserializeOwned + Clone> JSON<T> {
// Value returns the underlying value.
    // If not set yet, a new value is created.
    pub fn value(&mut self) -> &mut T {
        if self.val.is_none() {
            self.val = Some(self.pool.new());
        }
        self.val.as_mut().unwrap()
    }

// ValueOrZero returns the underlying value.
    // If the underlying value is nil, a zero value is returned.
    pub fn value_or_zero(&self) -> T {
        match &self.val {
            None => T::default(),
            Some(value) => (**value).clone(),
        }
    }

// Set the underlying value.
    pub fn set(&mut self, value: Option<Box<T>>) {
        self.val = value;
    }

// Recycle the underlying value.
    pub fn recycle(&mut self) {
        if let Some(value) = self.val.take() {
            self.pool.pool.lock().push(value);
        }
    }

// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let Some(value) = &self.val else { return Ok(msgp_append_nil(bytes)) };
        let mut buffer = get_byte_buffer();
        buffer.truncate(0);
        // enc.Encode appends a trailing newline
        let result = serde_json::to_writer(&mut buffer, &**value);
        buffer.push(b'\n');
        let res = match result {
            Err(err) => Err(Error::from(err)),
            Ok(()) => Ok(msgp_append_bytes(bytes, &buffer)),
        };
        put_byte_buffer(buffer);
        res
    }

// UnmarshalMsg will JSON marshal the value and wrap as a msgp byte array.
    // Nil values are supported.
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        if let Ok(bytes) = msgp_read_nil_bytes(bytes) {
            if let Some(value) = self.val.take() {
                self.pool.pool.lock().push(value);
            }
            self.val = None;
            return Ok(bytes);
        }
        let (value, bytes) = msgp_read_bytes_zc(bytes)?;
        if self.val.is_none() {
            self.val = Some(self.pool.new());
        } else {
            let item = T::default();
            **self.val.as_mut().unwrap() = item;
        }
        match serde_json::from_slice::<T>(value) {
            Ok(value) => {
                **self.val.as_mut().unwrap() = value;
                Ok(bytes)
            }
            Err(error) => Err(Error::from(error)),
        }
    }

// Msgsize returns the size of an empty JSON object.
    pub fn msgsize(&self) -> usize {
        self.pool.empty_sz
    }
}

impl<T: Default + Serialize + serde::de::DeserializeOwned + Clone + Send + Sync + 'static> Default for JSON<T> {
    fn default() -> Self {
        new_json_pool::<T>().new_json()
    }
}

impl<T: Default + Serialize + serde::de::DeserializeOwned + Clone + Send + Sync + 'static> Recycler for JSON<T> {
    fn recycle(&mut self) {
        JSON::<T>::recycle(self)
    }
}

impl<T: Default + Serialize + serde::de::DeserializeOwned + Clone + Send + Sync + 'static> RoundTripper for JSON<T> {
    fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        JSON::<T>::unmarshal_msg(self, bytes)
    }
    fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        JSON::<T>::marshal_msg(self, bytes)
    }
    fn msgsize(&self) -> usize {
        JSON::<T>::msgsize(self)
    }
    fn as_recycler(&mut self) -> Option<&mut dyn Recycler> {
        Some(self)
    }
}
