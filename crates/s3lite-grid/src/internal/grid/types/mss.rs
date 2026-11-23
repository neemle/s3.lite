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
use crate::internal::grid::types::bytes_msgp::{msgp_append_map_header, msgp_append_nil, msgp_append_string, msgp_is_nil, msgp_read_map_header_bytes, msgp_read_string_bytes};
use crate::internal::grid::types::constants::{MSGP_MAP_HEADER_SIZE, MSGP_NIL_SIZE, MSGP_STRING_PREFIX_SIZE, MSS_POOL};

// MSS is a map[string]string that can be serialized.
// It is not very efficient, but it is only used for easy parameter passing.
// None == nil map.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MSS(pub Option<HashMap<String, String>>);

impl MSS {
// Get returns the value for the given key.
    pub fn get_value(&self, key: &str) -> String {
        // TODO(port): Go handles a nil *MSS receiver; callers use Option<&MSS> if needed.
        match &self.0 {
            None => String::new(),
            Some(values) => values.get(key).cloned().unwrap_or_default(),
        }
    }

// Set a key, value pair.
    pub fn set(&mut self, key: &str, value: &str) {
        if self.0.is_none() {
            self.0 = Some(MSS_POOL.get_value());
        }
        self.0.as_mut().unwrap().insert(key.to_string(), value.to_string());
    }

// UnmarshalMsg deserializes m from the provided byte slice and returns the
    // remainder of bytes.
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut bytes = bytes;
        if msgp_is_nil(bytes) {
            bytes = &bytes[1..];
            self.0 = None;
            return Ok(bytes);
        }
        let (mut zb0002, rest) = msgp_read_map_header_bytes(bytes).map_err(|error| anyhow!("Values: {error}"))?;
        bytes = rest;
        let mut destination = match self.0.take() {
            None => HashMap::with_capacity(zb0002 as usize),
            Some(mut existing) => {
                if !existing.is_empty() {
                    existing.clear();
                }
                existing
            }
        };
        while zb0002 > 0 {
            zb0002 -= 1;
            let (za0001, rest) = msgp_read_string_bytes(bytes).map_err(|error| anyhow!("Values: {error}"))?;
            bytes = rest;
            let (za0002, rest) = msgp_read_string_bytes(bytes).map_err(|error| anyhow!("Values/{za0001}: {error}"))?;
            bytes = rest;
            destination.insert(za0001, za0002);
        }
        self.0 = Some(destination);
        Ok(bytes)
    }

// MarshalMsg appends the bytes representation of b to the provided byte slice.
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let Some(map) = &self.0 else { return Ok(msgp_append_nil(bytes)) };
        let mut output = msgp_append_map_header(bytes, map.len() as u32);
        for (za0001, za0002) in map.iter() {
            output = msgp_append_string(output, za0001);
            output = msgp_append_string(output, za0002);
        }
        Ok(output)
    }

// Msgsize returns an upper bound estimate of the number of bytes occupied by the serialized message.
    pub fn msgsize(&self) -> usize {
        let Some(map) = &self.0 else { return MSGP_NIL_SIZE };
        let mut size = MSGP_MAP_HEADER_SIZE;
        for (za0001, za0002) in map.iter() {
            size += MSGP_STRING_PREFIX_SIZE + za0001.len() + MSGP_STRING_PREFIX_SIZE + za0002.len();
        }
        size
    }

// Recycle the underlying map.
    pub fn recycle(&mut self) {
        if let Some(map) = self.0.take() {
            MSS_POOL.put(map);
        }
    }

// ToQuery constructs a URL query string from the MSS, including "?" if there are any keys.
    pub fn to_query(&self) -> String {
        let Some(map) = &self.0 else { return String::new() };
        if map.is_empty() {
            return String::new();
        }
        let mut buffer = String::new();
        buffer.push('?');
        let mut keys: Vec<&String> = Vec::with_capacity(map.len());
        for k in map.keys() {
            keys.push(k);
        }
        keys.sort();
        for k in keys {
            let value = &map[k];
            let key_escaped = url_QueryEscape(k);
            if buffer.len() > 1 {
                buffer.push('&');
            }
            buffer.push_str(&key_escaped);
            buffer.push('=');
            buffer.push_str(&url_QueryEscape(value));
        }
        buffer
    }
}

impl Recycler for MSS {
    fn recycle(&mut self) {
        MSS::recycle(self)
    }
}
