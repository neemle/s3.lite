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
use crate::internal::grid::types::bytes_msgp::{msgp_append_bytes, msgp_append_nil, msgp_read_bytes_zc, msgp_read_nil_bytes};
use crate::internal::grid::types::constants::{MSGP_ARRAY_HEADER_SIZE, MSGP_NIL_SIZE};

// Bytes provides a byte slice that can be serialized.
// None == nil slice.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Bytes(pub Option<Vec<u8>>);

impl Bytes {
// UnmarshalMsg deserializes b from the provided byte slice and returns the
    // remainder of bytes.
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        if let Ok(bytes) = msgp_read_nil_bytes(bytes) {
            if let Some(buffer) = self.0.take() {
                put_byte_buffer(buffer);
            }
            self.0 = None;
            return Ok(bytes);
        }
        let (value, bytes) = msgp_read_bytes_zc(bytes)?;
        let mut buffer = match self.0.take() {
            Some(buffer) if buffer.capacity() >= value.len() => buffer,
            current => Self::replacement_buffer(current, value.len()),
        };
        buffer.clear();
        buffer.extend_from_slice(value);
        self.0 = Some(buffer);
        Ok(bytes)
    }

// A buffer for `n` bytes to replace `cur`, which is too small.
    fn replacement_buffer(current: Option<Vec<u8>>, n: usize) -> Vec<u8> {
        if current.as_ref().map(std::vec::Vec::capacity).unwrap_or(0) == 0 && n <= MAX_BUFFER_SIZE {
            return get_byte_buffer_cap(n);
        }
        if let Some(value) = current {
            put_byte_buffer(value);
        }
        Vec::with_capacity(n)
    }

// MarshalMsg appends the bytes representation of b to the provided byte slice.
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        match &self.0 {
            None => Ok(msgp_append_nil(bytes)),
            Some(data) => Ok(msgp_append_bytes(bytes, data)),
        }
    }

// Msgsize returns an upper bound estimate of the number of bytes occupied by the serialized message.
    pub fn msgsize(&self) -> usize {
        match &self.0 {
            None => MSGP_NIL_SIZE,
            Some(data) => MSGP_ARRAY_HEADER_SIZE + data.len(),
        }
    }

// Recycle puts the Bytes back into the pool.
    pub fn recycle(&mut self) {
        if let Some(mut buffer) = self.0.take() {
            buffer.truncate(0);
            put_byte_buffer(buffer);
        }
    }
}

impl Recycler for Bytes {
    fn recycle(&mut self) {
        Bytes::recycle(self)
    }
}
