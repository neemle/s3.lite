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
use crate::internal::grid::types::bytes_msgp::{msgp_append_array_header, msgp_append_nil, msgp_read_array_header_bytes, msgp_read_nil_bytes, new_array_of};
use crate::internal::grid::types::constants::{MSGP_ARRAY_HEADER_SIZE, MSGP_NIL_SIZE};
use crate::internal::grid::types::array_of::ArrayOf;

// Array provides a wrapper for an underlying array of serializable objects.
pub struct Array<T: RoundTripper> {
    pub pool: Arc<ArrayOf<T>>,
    pub val: Option<Vec<T>>,
}

impl<T: RoundTripper> Array<T> {
// Msgsize returns the size of the array in bytes.
    pub fn msgsize(&self) -> usize {
        let Some(value) = &self.val else { return MSGP_NIL_SIZE };
        let mut size = MSGP_ARRAY_HEADER_SIZE;
        for element in value.iter() {
            size += element.msgsize();
        }
        size
    }

// Value returns the underlying value.
    // Regular append mechanics should be observed.
    // If no value has been set yet, a new array is created.
    pub fn value(&mut self) -> &mut Vec<T> {
        if self.val.is_none() {
            self.val = Some(self.pool.new_a(10));
        }
        self.val.as_mut().unwrap()
    }

// Append a value to the underlying array.
    // The returned Array is always the same as the one called.
    pub fn append(&mut self, value: Vec<T>) -> &mut Self {
        if self.val.is_none() {
            self.val = Some(self.pool.new_a(value.len() as u32));
        }
        self.val.as_mut().unwrap().extend(value);
        self
    }

// Set the underlying value.
    pub fn set(&mut self, value: Option<Vec<T>>) {
        self.val = value;
    }

// Recycle the underlying value.
    pub fn recycle(&mut self) {
        if let Some(value) = self.val.take() {
            self.pool.put_a(value);
        }
    }

// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let Some(value) = &self.val else { return Ok(msgp_append_nil(bytes)) };
        if value.len() as u64 > u32::MAX as u64 {
            return Err(anyhow!("array: length of array exceeds math.MaxUint32"));
        }
        let mut bytes = msgp_append_array_header(bytes, value.len() as u32);
        for element in value.iter() {
            bytes = element.marshal_msg(bytes)?;
        }
        Ok(bytes)
    }

// UnmarshalMsg will JSON marshal the value and wrap as a msgp byte array.
    // Nil values are supported.
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        if let Ok(bytes) = msgp_read_nil_bytes(bytes) {
            if let Some(value) = self.val.take() {
                self.pool.put_a(value);
            }
            self.val = None;
            return Ok(bytes);
        }
        let (length, mut bytes) = msgp_read_array_header_bytes(bytes)?;
        if self.val.is_none() {
            self.val = Some(self.pool.new_a(length));
        } else {
            self.val.as_mut().unwrap().clear();
        }
        for _ in 0..length {
            let mut element = self.pool.new_e();
            bytes = element.unmarshal_msg(bytes)?;
            self.val.as_mut().unwrap().push(element);
        }
        Ok(bytes)
    }
}

impl<T: RoundTripper> Default for Array<T> {
    fn default() -> Self {
        new_array_of::<T>(|| T::default()).new()
    }
}

impl<T: RoundTripper> Recycler for Array<T> {
    fn recycle(&mut self) {
        Array::<T>::recycle(self)
    }
}

impl<T: RoundTripper> RoundTripper for Array<T> {
    fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        Array::<T>::unmarshal_msg(self, bytes)
    }
    fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Array::<T>::marshal_msg(self, bytes)
    }
    fn msgsize(&self) -> usize {
        Array::<T>::msgsize(self)
    }
    fn as_recycler(&mut self) -> Option<&mut dyn Recycler> {
        Some(self)
    }
}
