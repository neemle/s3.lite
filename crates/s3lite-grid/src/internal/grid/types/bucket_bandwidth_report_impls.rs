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
use crate::internal::grid::types::bytes_msgp::{msgp_read_map_header_bytes, msgp_skip_value};

impl RoundTripper for crate::internal::bucket::bandwidth::BucketBandwidthReport {
    fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (n, mut rest) = msgp_read_map_header_bytes(bytes)?;
        for _ in 0..n * 2 {
            rest = msgp_skip_value(rest)?;
        }
        Ok(rest)
    }
    fn marshal_msg(&self, mut bytes: Vec<u8>) -> Result<Vec<u8>> {
        bytes.push(0x80);
        Ok(bytes)
    }
    fn msgsize(&self) -> usize {
        1
    }
}
