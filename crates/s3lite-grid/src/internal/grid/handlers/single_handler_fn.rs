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
use crate::internal::grid::handlers::remote_err::RemoteErr;

// SingleHandlerFn is handlers for one to one requests.
// A non-nil error value will be returned as RemoteErr(msg) to client.
// No client information or cancellation (deadline) is available.
// Include this in payload if needed.
// Payload should be recycled with PutByteBuffer if not needed after the call.
pub type SingleHandlerFn = Arc<dyn Fn(Vec<u8>) -> (Option<Vec<u8>>, Option<RemoteErr>) + Send + Sync>;
