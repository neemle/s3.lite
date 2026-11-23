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
use crate::common::seen::Seen;
use crate::common::reply::Reply;
use crate::common::responder::Responder;
use crate::common::head_read::accept_loop;

/// A fake peer listening on 127.0.0.1:<ephemeral>; `seen()` is the request log.
pub struct FakeServer {
    pub addr: SocketAddr,
    pub(super) seen: Arc<Mutex<Vec<Seen>>>,
    pub(super) task: tokio::task::JoinHandle<()>,
}

impl FakeServer {
pub async fn start(responder: impl Fn(&Seen) -> Reply + Send + Sync + 'static) -> FakeServer {
        let tcp_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        FakeServer::serve(tcp_listener, Arc::new(responder))
    }

/// Starts a peer on a port that was reserved earlier (the "node comes back" half of the offline / online tests).
    pub async fn start_on(address: SocketAddr, responder: impl Fn(&Seen) -> Reply + Send + Sync + 'static) -> FakeServer {
        let tcp_listener = TcpListener::bind(address).await.unwrap();
        FakeServer::serve(tcp_listener, Arc::new(responder))
    }

fn serve(tcp_listener: TcpListener, responder: Responder) -> FakeServer {
        let address = tcp_listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let task = tokio::spawn(accept_loop(tcp_listener, log, responder));
        FakeServer { addr: address, seen, task }
    }

pub fn host(&self) -> String {
        self.addr.to_string()
    }

pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

/// The requests that are not health probes (nor grid upgrades).
    pub fn calls(&self) -> Vec<Seen> {
        self.seen()
            .into_iter()
            .filter(|request| !request.path.ends_with("/health") && !request.path.contains("/grid/"))
            .collect()
    }
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}
