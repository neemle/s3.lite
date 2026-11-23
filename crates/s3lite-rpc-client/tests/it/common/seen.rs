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

/// One request as the fake peer saw it.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}
