use base64::Engine as _;
use anyhow::{Result, anyhow};
use async_trait::async_trait;
use parking_lot::Mutex;
use s3lite_etcd::{EtcdClient, KvBackend, RawEvent, RawWatch};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Notify, broadcast};
use crate::gateway::b64_webhook::accept_webhook_connections;
use crate::gateway::seen::Seen;

/// A bare HTTP/1.1 server for the operator webhook: answers every request with the configured status and body and
/// remembers the requests.
pub struct Webhook {
    pub endpoint: String,
    pub requests: Arc<Mutex<Vec<Seen>>>,
    pub reply: Arc<Mutex<(u16, String)>>,
    /// the next this many connections are closed without an answer
    pub drop_next: Arc<Mutex<usize>>,
}

impl Webhook {
pub async fn start() -> Webhook {
        let tcp_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/webhook?x=1", tcp_listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let reply = Arc::new(Mutex::new((200u16, String::new())));
        let drop_next = Arc::new(Mutex::new(0usize));
        let (rq, rp, dropping) = (requests.clone(), reply.clone(), drop_next.clone());
        tokio::spawn(accept_webhook_connections(tcp_listener, rq, rp, dropping));
        Webhook {
            endpoint,
            requests,
            reply,
            drop_next,
        }
    }

pub fn set_reply(&self, status: u16, body: &str) {
        *self.reply.lock() = (status, body.to_string());
    }
}
