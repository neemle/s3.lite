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
use crate::gateway::state::State;
use crate::gateway::seen::Seen;

pub fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

// the keys a range selects: the key itself, or every key below it
pub(super) fn select(state: &State, key: &[u8], prefix: bool) -> Vec<Vec<u8>> {
    state.kv.keys().filter(|k| if prefix { k.starts_with(key) } else { k.as_slice() == key }).cloned().collect()
}

// the end of the range of every key below `key`
pub(super) fn prefix_end(key: &[u8]) -> Vec<u8> {
    let mut end = key.to_vec();
    while let Some(last) = end.pop() {
        if last < 0xff {
            end.push(last + 1);
            return end;
        }
    }
    vec![0]
}

/// Whether the next connection is one of those the webhook has to close without an answer (and counts it).
fn drop_this_connection(dropping: &Mutex<usize>) -> bool {
    let mut remaining = dropping.lock();
    if *remaining == 0 {
        return false;
    }
    *remaining -= 1;
    true
}

pub(super) async fn accept_webhook_connections(
    tcp_listener: tokio::net::TcpListener,
    rq: Arc<Mutex<Vec<Seen>>>,
    rp: Arc<Mutex<(u16, String)>>,
    dropping: Arc<Mutex<usize>>,
) {
    loop {
        let Ok((mut text, _)) = tcp_listener.accept().await else { return };
        if drop_this_connection(&dropping) {
            continue;
        }
        let (rq, rp) = (rq.clone(), rp.clone());
        tokio::spawn(async move { serve_webhook(&mut text, &rq, &rp).await });
    }
}

async fn serve_webhook(tcp_stream: &mut tokio::net::TcpStream, rq: &Mutex<Vec<Seen>>, rp: &Mutex<(u16, String)>) {
    let mut buffer = vec![0u8; 8192];
    let n = tcp_stream.read(&mut buffer).await.unwrap_or(0);
    let head = String::from_utf8_lossy(&buffer[..n]).to_string();
    let mut first = head.lines().next().unwrap_or("").split_whitespace();
    let (method, target) = (
        first.next().unwrap_or("").to_string(),
        first.next().unwrap_or("").to_string(),
    );
    let auth = head
        .lines()
        .find(|item| item.to_ascii_lowercase().starts_with("authorization:"))
        .map(|item| item[14..].trim().to_string());
    rq.lock().push((method, target, auth));
    let (status, body) = rp.lock().clone();
    let message = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = tcp_stream.write_all(message.as_bytes()).await;
}
