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
use crate::internal::grid::handlers::stream_handler_fn::StreamHandlerFn;

// StreamHandler handles server to caller streams, with flow control: the caller releases the output capacity
// as it takes the responses.
#[derive(Clone)]
pub struct StreamHandler {
    // Handle an incoming request. Initial payload is sent.
    // Response packets can be sent at any time.
    // Any non-nil error sent as response means no more responses are sent.
    pub handle: StreamHandlerFn,

    // Subroute for handler.
    // Subroute must be static and clients should specify a matching subroute.
    // Should not be set unless there are different handlers for the same HandlerID.
    pub subroute: String,

    // OutCapacity is the output capacity. If <= 0 capacity will be 1.
    pub out_capacity: i32,
}
