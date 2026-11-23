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

// Cancellation causes the grid sends to its peers as text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum GridCtxError {
    #[error("context canceled")]
    Canceled,
    #[error("context deadline exceeded")]
    DeadlineExceeded,
}

impl s3lite_errkit::WireCode for GridCtxError {
    const ALL: &'static [GridCtxError] = &[
        GridCtxError::Canceled,
        GridCtxError::DeadlineExceeded,
    ];
}
