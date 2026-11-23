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
use crate::internal::grid::handlers::constants_handler::HANDLER_LAST;
use crate::internal::grid::handlers::single_handler_fn::SingleHandlerFn;
use crate::internal::grid::handlers::stream_handler::StreamHandler;
use crate::internal::grid::handlers::sub_handler_id::SubHandlerID;

pub struct Handlers {
    pub single: Vec<Option<SingleHandlerFn>>,             // [handlerLast]
    pub streams: Vec<Option<Arc<StreamHandler>>>,         // [handlerLast]

    pub sub_single: HashMap<SubHandlerID, SingleHandlerFn>,
    pub sub_streams: HashMap<SubHandlerID, Arc<StreamHandler>>,
}

impl Default for Handlers {
    fn default() -> Self {
        Handlers {
            single: vec![None; HANDLER_LAST.0 as usize],
            streams: vec![None; HANDLER_LAST.0 as usize],
            sub_single: HashMap::new(),
            sub_streams: HashMap::new(),
        }
    }
}

impl Handlers {
pub fn init(&mut self) {
        self.sub_single = HashMap::new();
        self.sub_streams = HashMap::new();
    }

pub(crate) fn has_any(&self, id: HandlerID) -> bool {
        self.single[id.0 as usize].is_some() || self.streams[id.0 as usize].is_some()
    }

pub(crate) fn has_subhandler(&self, id: SubHandlerID) -> bool {
        self.sub_single.contains_key(&id) || self.sub_streams.contains_key(&id)
    }
}
