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

// NoPayload is a type that can be used for handlers that do not use a payload.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoPayload {}

impl NoPayload {
// Msgsize returns 0.
    pub fn msgsize(&self) -> usize {
        0
    }

// UnmarshalMsg satisfies the interface, but is a no-op.
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        Ok(bytes)
    }

// MarshalMsg satisfies the interface, but is a no-op.
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(bytes)
    }

// Recycle is a no-op.
    pub fn recycle(&mut self) {}
}

impl Recycler for NoPayload {
    fn recycle(&mut self) {}
}
