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
use crate::internal::grid::types::bytes_msgp::{rt_serde_marshal, rt_serde_size, rt_serde_unmarshal};

impl<K, V> RoundTripper for HashMap<K, V>
where
    K: Serialize + serde::de::DeserializeOwned + Eq + std::hash::Hash + Send + Sync + 'static,
    V: Serialize + serde::de::DeserializeOwned + Send + Sync + 'static,
{
    fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        rt_serde_unmarshal(self, bytes)
    }
    fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        rt_serde_marshal(self, bytes)
    }
    fn msgsize(&self) -> usize {
        rt_serde_size(self)
    }
}
