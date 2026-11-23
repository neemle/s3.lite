use crate::internal::grid::connection::ContextDialer;
use crate::internal::grid::grid::{NetConn, connect_ws};
use crate::internal::grid::manager::{
    HttpHandlerFunc, HttpRequest, Manager, ManagerOptions, ROUTE_PATH, UpgradeFn, new_manager,
};
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use s3lite_ctx::Ctx;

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
