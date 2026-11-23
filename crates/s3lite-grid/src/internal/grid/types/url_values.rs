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
use crate::internal::grid::types::bytes_msgp::{msgp_append_array_header, msgp_append_map_header, msgp_append_string, msgp_read_array_header_bytes, msgp_read_map_header_bytes, msgp_read_string_bytes};
use crate::internal::grid::types::constants::{MSGP_ARRAY_HEADER_SIZE, MSGP_MAP_HEADER_SIZE, MSGP_STRING_PREFIX_SIZE, URL_VALUES_POOL};

// URLValues can be used for url.Values.
// None == nil map.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct URLValues(pub Option<HashMap<String, Vec<String>>>);

impl URLValues {
// Values returns the url.Values.
    // If u is nil, an empty url.Values is returned.
    // The values are a shallow copy of the underlying map.
    pub fn get_all_values(&self) -> url_Values {
        match &self.0 {
            None => url_Values::default(),
            Some(map) => url_Values(map.clone()),
        }
    }

// Recycle the underlying map.
    pub fn recycle(&mut self) {
        if let Some(mut value) = self.0.take() {
            value.clear();
            URL_VALUES_POOL.put(value);
        }
    }

// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let empty = HashMap::new();
        let values = self.0.as_ref().unwrap_or(&empty);
        let mut output = bytes;
        output.reserve(self.msgsize());
        output = msgp_append_map_header(output, values.len() as u32);
        for (zb0006, zb0007) in values.iter() {
            output = msgp_append_string(output, zb0006);
            output = msgp_append_array_header(output, zb0007.len() as u32);
            for zb0008 in 0..zb0007.len() {
                output = msgp_append_string(output, &zb0007[zb0008]);
            }
        }
        Ok(output)
    }

// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut bytes = bytes;
        let (mut zb0004, rest) = msgp_read_map_header_bytes(bytes)?;
        bytes = rest;
        if self.0.is_none() {
            self.0 = Some(URL_VALUES_POOL.get_value());
        }
        let values = self.0.as_mut().unwrap();
        if !values.is_empty() {
            values.clear();
        }

        while zb0004 > 0 {
            zb0004 -= 1;
            let (zb0001, rest) = msgp_read_string_bytes(bytes)?;
            bytes = rest;
            let (zb0005, rest) = msgp_read_array_header_bytes(bytes).map_err(|error| anyhow!("{zb0001}: {error}"))?;
            bytes = rest;
            let mut zb0002: Vec<String> = Vec::with_capacity(zb0005 as usize);
            for zb0003 in 0..zb0005 as usize {
                let (text, rest) = msgp_read_string_bytes(bytes).map_err(|error| anyhow!("{zb0001}/{zb0003}: {error}"))?;
                bytes = rest;
                zb0002.push(text);
            }
            values.insert(zb0001, zb0002);
        }
        Ok(bytes)
    }

// Msgsize returns an upper bound estimate of the number of bytes occupied by the serialized message
    pub fn msgsize(&self) -> usize {
        let mut size = MSGP_MAP_HEADER_SIZE;
        if let Some(values) = &self.0 {
            for (zb0006, zb0007) in values.iter() {
                size += MSGP_STRING_PREFIX_SIZE + zb0006.len() + MSGP_ARRAY_HEADER_SIZE;
                size += zb0007.iter().map(|zb0008| MSGP_STRING_PREFIX_SIZE + zb0008.len()).sum::<usize>();
            }
        }
        size
    }
}

impl Recycler for URLValues {
    fn recycle(&mut self) {
        URLValues::recycle(self)
    }
}
