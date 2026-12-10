//! The KES REST client against a KES server on loopback: what the client sends for every API call, and how it reads
//! an answer of the protocol, an error status, a body that is not what the protocol says and an endpoint that is
//! not there. The server is a double of the external KES, not of s3.lite.
use super::*;
use crate::internal::kms::tls::Certificate;
use crate::kes_client::kes_impl::KesHttp;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::TcpListener;

/// One answer of the fake KES: an HTTP status and a body.
#[derive(Clone)]
pub(crate) struct Answer {
    status: u16,
    body: String,
}

pub(crate) fn json_answer(status: u16, value: Value) -> Answer {
    Answer { status, body: value.to_string() }
}

pub(crate) fn text_answer(status: u16, body: &str) -> Answer {
    Answer { status, body: body.to_string() }
}

/// A request the fake KES answered.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Seen {
    pub method: String,
    pub target: String,
    pub body: String,
}

/// The fake KES: the endpoint to dial and every request it answered, in order.
pub(crate) struct FakeKes {
    pub endpoint: String,
    pub seen: Arc<Mutex<Vec<Seen>>>,
}

impl FakeKes {
    /// The requests this server answered.
    pub fn requests(&self) -> Vec<Seen> {
        self.seen.lock().expect("the request log").clone()
    }
}

/// One line of a request, trimmed; None when the peer hung up.
async fn read_line(reader: &mut BufReader<tokio::net::tcp::OwnedReadHalf>) -> Option<String> {
    let mut line = String::new();
    match reader.read_line(&mut line).await {
        Ok(0) => None,
        Ok(_) => Some(line.trim_end().to_string()),
        Err(_) => None,
    }
}

/// Serves the answers keyed by their `METHOD /path` on a free port; every other request gets a 404.
pub(crate) async fn fake_kes(answers: Vec<(&str, Answer)>) -> FakeKes {
    let answers: HashMap<String, Answer> = answers.into_iter().map(|(target, answer)| (target.to_string(), answer)).collect();
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let endpoint = format!("http://{}", listener.local_addr().expect("the address of the fake KES"));
    let seen: Arc<Mutex<Vec<Seen>>> = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else { return };
            let answers = answers.clone();
            let seen = log.clone();
            tokio::spawn(async move {
                let (reader, mut writer) = socket.into_split();
                let mut reader = BufReader::new(reader);
                let Some(request_line) = read_line(&mut reader).await else { return };
                let mut words = request_line.split(' ');
                let (Some(method), Some(target)) = (words.next(), words.next()) else { return };
                let mut length = 0usize;
                loop {
                    let Some(line) = read_line(&mut reader).await else { return };
                    if line.is_empty() {
                        break;
                    }
                    if line.len() > 15 && line[..15].eq_ignore_ascii_case("content-length:") {
                        length = line[15..].trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0u8; length];
                if reader.read_exact(&mut body).await.is_err() {
                    return;
                }
                let answer = answers.get(&format!("{method} {target}")).cloned().unwrap_or_else(|| json_answer(404, json!({ "message": "key does not exist" })));
                seen.lock().expect("the request log").push(Seen { method: method.to_string(), target: target.to_string(), body: String::from_utf8_lossy(&body).to_string() });
                let reason = http::StatusCode::from_u16(answer.status).ok().and_then(|status| status.canonical_reason()).unwrap_or("");
                let head = format!("HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", answer.status, reason, answer.body.len());
                if writer.write_all(head.as_bytes()).await.is_err() {
                    return;
                }
                let _ = writer.write_all(answer.body.as_bytes()).await;
            });
        }
    });
    FakeKes { endpoint, seen }
}

/// A KES server that hangs up without answering anything.
async fn broken_kes() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let endpoint = format!("http://{}", listener.local_addr().expect("the address of the broken KES"));
    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else { return };
            drop(socket);
        }
    });
    endpoint
}

/// An endpoint of a port nobody listens on.
async fn closed_endpoint() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let endpoint = format!("http://{}", listener.local_addr().expect("the address of the closed port"));
    drop(listener);
    endpoint
}

/// A client of the KES servers at `endpoints`, authenticating with a generated API-key certificate.
pub(crate) fn client_for(endpoints: Vec<String>) -> Client {
    let certificate: Certificate = crate::kes_client::kes_impl::generate_certificate(&[7u8; 32]);
    Client::new(endpoints, KesHttp::new(Vec::new(), Box::new(move || certificate.clone())))
}

/// The endpoint of a running fake, as a single-element list.
fn endpoint_of(server: &FakeKes) -> Vec<String> {
    vec![server.endpoint.clone()]
}

#[path = "kes_tests/key_api_tests.rs"]
mod key_api_tests;
