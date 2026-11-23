use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use crate::scripted_http::req::Req;
use crate::scripted_http::resp::Resp;
use crate::scripted_http::handler::Handler;
use crate::scripted_http::accept_head::{accept_early, accept_loop};

/// Running fake endpoint; dropping it stops the accept loop.
pub struct Fake {
    pub addr: std::net::SocketAddr,
    log: Arc<Mutex<Vec<Req>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Fake {
pub async fn start(handler: impl Fn(&Req) -> Resp + Send + Sync + 'static) -> Fake {
        Fake::start_on("127.0.0.1:0", handler).await
    }

/// Like [`Fake::start`] on a chosen address (to bring an endpoint back at a known port).
    pub(crate) async fn start_on(address: &str, handler: impl Fn(&Req) -> Resp + Send + Sync + 'static) -> Fake {
        let listener = TcpListener::bind(address).await.expect("bind");
        let address = listener.local_addr().expect("addr");
        let log: Arc<Mutex<Vec<Req>>> = Arc::new(Mutex::new(Vec::new()));
        let handler: Arc<Handler> = Arc::new(handler);
        let task = tokio::spawn(accept_loop(listener, handler, log.clone()));
        Fake { addr: address, log, task }
    }

/// Answers as soon as the request head is in, without reading the body (an early rejection of a big upload).
    pub async fn start_early(response: Resp) -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("addr");
        let log: Arc<Mutex<Vec<Req>>> = Arc::new(Mutex::new(Vec::new()));
        let task = tokio::spawn(accept_early(listener, response));
        Fake { addr: address, log, task }
    }

/// `host:port` as the client endpoint.
    pub fn host(&self) -> String {
        self.addr.to_string()
    }

pub fn requests(&self) -> Vec<Req> {
        self.log.lock().unwrap().clone()
    }

pub fn count(&self) -> usize {
        self.log.lock().unwrap().len()
    }

pub fn last(&self) -> Req {
        self.log.lock().unwrap().last().cloned().expect("no request received")
    }
}
