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

// StreamHandlerFn must process a request with its initial payload and answer on 'out'.
// The handler should never close out.
// Buffers sent on out can not be referenced once sent.
// Streams only carry data from the server to the caller: no node sends input messages on a stream.
pub type StreamHandlerFn = Arc<dyn Fn(Ctx, Vec<u8>, mpsc::Sender<Vec<u8>>) -> BoxFuture<'static, Option<RemoteErr>> + Send + Sync>;
