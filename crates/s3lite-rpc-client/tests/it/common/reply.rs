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

/// The answer of the fake peer.
pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Reply {
pub fn ok(body: &[u8]) -> Reply {
        Reply {
            status: 200,
            body: body.to_vec(),
        }
    }

pub fn status(status: u16, body: &str) -> Reply {
        Reply {
            status,
            body: body.as_bytes().to_vec(),
        }
    }
}
