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
use crate::internal::grid::debug::constants::DEBUG_SHUTDOWN;
use crate::internal::grid::debug::http_test_server::HttpTestServer;
use crate::internal::grid::debug::mux_router::MuxRouter;
use crate::internal::grid::debug::grid_request::{dummy_request_validate, must, start_http_server};

// TestGrid contains a grid of servers for testing purposes.
// TODO(port): httptest.Server / net.Listener / mux.Router
pub struct TestGrid {
    pub servers: Vec<HttpTestServer>,
    pub listeners: Vec<std::net::TcpListener>,
    pub managers: Vec<Arc<Manager>>,
    pub mux: Vec<MuxRouter>,
    pub hosts: Vec<String>,
    pub cleanup_once: std::sync::Once,
    pub cancel: Ctx,
}

impl TestGrid {
// Cleanup will clean up the test grid.
    pub fn cleanup(&self) {
        self.cancel.cancel();
        self.cleanup_once.call_once(|| {
            for manager in &self.managers {
                manager.debug_msg(DEBUG_SHUTDOWN, &[]);
            }
            for server in &self.servers {
                server.close();
            }
            // the listeners are closed when the TestGrid is dropped
        });
    }

// addServer serves the manager on the listener.
    pub(super) fn add_server(&mut self, manager: Arc<Manager>, listener: std::net::TcpListener) {
        let router = MuxRouter::new();
        router.handle(ROUTE_PATH, manager.handler(Arc::new(dummy_request_validate)));
        self.managers.push(manager);
        let l2 = must(listener.try_clone(), "a listener can be cloned");
        self.servers.push(start_http_server(listener, &router));
        self.listeners.push(l2);
        self.mux.push(router);
    }
}
