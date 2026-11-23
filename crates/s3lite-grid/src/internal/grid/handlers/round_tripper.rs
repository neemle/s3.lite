use s3lite_ctx::Ctx;
use crate::internal::grid::msg::HandlerID;
use crate::internal::grid::types::{MSS, NoPayload, Recycler, URLValues};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use futures::future::BoxFuture;
use tokio::sync::mpsc;
use crate::internal::grid::connection::grid_log_once_if;
use crate::internal::grid::grid::ERR_DISCONNECTED;
use crate::internal::grid::manager::Manager;
use crate::internal::grid::trace::TraceParam;
use s3lite_types::cmd::byte_pool::{get_byte_buffer_cap, put_byte_buffer};
use crate::internal::grid::Bytes;
use anyhow::anyhow;
use std::collections::HashMap;
use crate::internal::bpool;
use std::any::Any;
use crate::internal::grid::stream::Stream;

// RoundTripper provides an interface for type roundtrip serialization.
// (msgp.Unmarshaler + msgp.Marshaler + msgp.Sizer + comparable)
pub trait RoundTripper: Default + Send + Sync + 'static {
    fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]>;
    fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>>;
    fn msgsize(&self) -> usize;

    // Go: `rAny.(Recycler)` type assertion. Override to return Some(self) for Recycler types.
    fn as_recycler(&mut self) -> Option<&mut dyn Recycler> {
        None
    }
}
