use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::{
    Manager, ManagerOptions, NetDialer, ROUTE_PATH, connect_ws, dummy_new_token,
    dummy_token_validate, new_manager,
};
use s3lite_http::internal::http::{ConnSettings, RoundTripper};
use s3lite_rpc_client::cmd::{StorageRESTClient, new_storage_rest_client};
use s3lite_rpc_client::RpcClientHost;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use crate::common::constants::TOKEN;

/// The host the tests hand to the clients: the real HTTP transport, a fixed token, the managers a test hands in.
pub struct TestEnv {
    pub(super) transport: Arc<dyn RoundTripper>,
    pub grid: Mutex<Option<Arc<Manager>>>,
    pub lock_grid: Mutex<Option<Arc<Manager>>>,
}

impl RpcClientHost for TestEnv {
    fn internode_transport(&self) -> Option<Arc<dyn RoundTripper>> {
        Some(self.transport.clone())
    }

    fn cached_auth_token(&self) -> Box<dyn Fn() -> String + Send + Sync> {
        Box::new(|| {
            if crate::panics::PANIC_IN_TOKEN.with(std::cell::Cell::get) {
                panic!("token function panicked");
            }
            TOKEN.to_string()
        })
    }

    fn drive_max_timeout(&self) -> Duration {
        Duration::from_secs(5)
    }

    fn grid(&self) -> Option<Arc<Manager>> {
        self.grid.lock().unwrap().clone()
    }

    fn lock_grid(&self) -> Option<Arc<Manager>> {
        self.lock_grid.lock().unwrap().clone()
    }
}
