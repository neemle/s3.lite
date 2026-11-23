use s3lite_grid::internal::grid::*;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use crate::support::constants::TIMEOUT;

// rustls needs a process wide crypto provider when a configuration is built without naming one.
pub fn install_crypto_provider() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

// connection.go shouldConnect for (local, remote)
pub fn should_connect(local: &str, remote: &str) -> bool {
    let forward = xxhash_rust::xxh3::xxh3_64(format!("{local}{remote}").as_bytes());
    let backward = xxhash_rust::xxh3::xxh3_64(format!("{remote}{local}").as_bytes());
    if forward == backward {
        return local < remote;
    }
    forward < backward
}

// A host name for which the node `fixed` does (`dials`) or does not dial.
pub fn peer_name(fixed: &str, dials: bool) -> String {
    (0..10_000).map(|n| format!("http://peer-{n}:9000")).find(|candidate| should_connect(fixed, candidate) == dials).unwrap()
}

pub fn options(local: &str, hosts: Vec<String>) -> ManagerOptions {
    ManagerOptions {
        dialer: Some(connect_ws(None, Arc::new(dummy_new_token), None)),
        local: local.to_string(),
        hosts,
        auth_fn: Some(Arc::new(dummy_new_token)),
        auth_token: Some(Arc::new(dummy_token_validate)),
        route_path: ROUTE_PATH.to_string(),
        ..Default::default()
    }
}

// The HTTP upgrade request of a websocket client.
pub fn upgrade_request(address: &str, key: &str) -> String {
    format!(
        "GET /minio/grid/v1 HTTP/1.1\r\nHost: {address}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nAuthorization: Bearer debug\r\nX-Minio-Time: 1\r\n\r\n"
    )
}

pub async fn read_head(stream: &mut (impl tokio::io::AsyncRead + Unpin)) -> String {
    let mut head = vec![];
    let mut one = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        tokio::time::timeout(TIMEOUT, stream.read_exact(&mut one)).await.expect("head within 5s").unwrap();
        head.push(one[0]);
    }
    String::from_utf8(head).unwrap()
}

// A masked client frame with the given first header byte (FIN and opcode) and payload.
pub fn client_frame(first: u8, payload: &[u8]) -> Vec<u8> {
    let mask = [0x11u8, 0x22, 0x33, 0x44];
    let mut frame = vec![first];
    match payload.len() {
        length if length <= 125 => frame.push(0x80 | length as u8),
        length if length <= 0xffff => {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(length as u16).to_be_bytes());
        }
        length => {
            frame.push(0x80 | 127);
            frame.extend_from_slice(&(length as u64).to_be_bytes());
        }
    }
    frame.extend_from_slice(&mask);
    frame.extend(payload.iter().enumerate().map(|(index, byte)| byte ^ mask[index % 4]));
    frame
}

// An unmasked server frame with the given first header byte (FIN and opcode) and payload.
pub fn server_frame(first: u8, payload: &[u8]) -> Vec<u8> {
    let mut frame = vec![first];
    match payload.len() {
        length if length <= 125 => frame.push(length as u8),
        length if length <= 0xffff => {
            frame.push(126);
            frame.extend_from_slice(&(length as u16).to_be_bytes());
        }
        length => {
            frame.push(127);
            frame.extend_from_slice(&(length as u64).to_be_bytes());
        }
    }
    frame.extend_from_slice(payload);
    frame
}

// One frame as the manager sent it: first header byte and payload.
pub async fn read_raw_frame(stream: &mut (impl tokio::io::AsyncRead + Unpin)) -> (u8, Vec<u8>) {
    let mut head = [0u8; 2];
    tokio::time::timeout(TIMEOUT, stream.read_exact(&mut head)).await.expect("frame within 5s").unwrap();
    let length = match head[1] & 0x7f {
        126 => {
            let mut bytes = [0u8; 2];
            stream.read_exact(&mut bytes).await.unwrap();
            u16::from_be_bytes(bytes) as usize
        }
        127 => {
            let mut bytes = [0u8; 8];
            stream.read_exact(&mut bytes).await.unwrap();
            u64::from_be_bytes(bytes) as usize
        }
        length => length as usize,
    };
    let mut payload = vec![0u8; length];
    stream.read_exact(&mut payload).await.unwrap();
    (head[0], payload)
}

// Unpacks the frame of a message: the messages it carries, merged ones included.
pub(super) fn unpack(data: &[u8]) -> Vec<Message> {
    let mut message = Message::default();
    let (_sub, mut rest) = message.parse(data).unwrap();
    if message.op != OP_MERGED {
        return vec![message];
    }
    let mut messages = vec![];
    for _ in 0..message.seq {
        let (one, remaining) = s3lite_msgp::read_bytes_zc(rest).unwrap();
        rest = remaining;
        let mut inner = Message::default();
        inner.parse(one).unwrap();
        messages.push(inner);
    }
    messages
}

pub async fn eventually(what: &str, mut condition: impl FnMut() -> bool) {
    let start = tokio::time::Instant::now();
    while !condition() {
        assert!(start.elapsed() < TIMEOUT, "timed out waiting for: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

// `eventually` for conditions that need longer than the usual five seconds (timeouts of the connection itself).
pub async fn eventually_within(what: &str, seconds: u64, mut condition: impl FnMut() -> bool) {
    let start = tokio::time::Instant::now();
    while !condition() {
        assert!(start.elapsed() < Duration::from_secs(seconds), "timed out waiting for: {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
