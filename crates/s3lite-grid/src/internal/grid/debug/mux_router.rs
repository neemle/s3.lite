use crate::internal::grid::manager::HttpHandlerFunc;
use std::collections::HashMap;
use std::sync::Arc;

// mux Router: exact-path routes only (all the test grid needs).
#[derive(Clone, Default)]
pub struct MuxRouter {
    pub(super) routes: Arc<parking_lot::Mutex<HashMap<String, HttpHandlerFunc>>>,
}

impl MuxRouter {
pub fn new() -> MuxRouter {
        MuxRouter::default()
    }

pub fn handle(&self, path: &str, handler: HttpHandlerFunc) {
        self.routes.lock().insert(path.to_string(), handler);
    }
}
