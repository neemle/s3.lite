use crate::internal::grid::msg::HandlerID;
use std::sync::Arc;
use std::collections::HashMap;
use crate::internal::grid::handlers::HANDLER_LAST;
use crate::internal::grid::handlers::SingleHandlerFn;
use crate::internal::grid::handlers::StreamHandler;
use crate::internal::grid::handlers::SubHandlerID;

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
