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

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct SubHandlerID(pub [u8; 32]);

impl Default for SubHandlerID {
    fn default() -> Self {
        SubHandlerID([0u8; 32])
    }
}

impl SubHandlerID {
pub(crate) fn with_handler(mut self, id: HandlerID) -> SubHandlerID {
        self.0[0] = id.0;
        self.0[1] = 0; // Reserved
        self
    }

// (Go: nil receiver returns "")
    pub fn string(&self) -> String {
        self.0.iter().map(|byte| format!("{byte:02x}")).collect::<String>()
    }
}
