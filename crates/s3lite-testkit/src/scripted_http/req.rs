use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// One request as received by the server.
#[derive(Debug, Clone, Default)]
pub struct Req {
    pub method: String,
    /// Raw request target (path and query, still percent encoded).
    pub target: String,
    /// Path part of the target, still percent encoded.
    pub path: String,
    /// Decoded query pairs in wire order (a valueless key has an empty value).
    pub query: Vec<(String, String)>,
    /// Header names are lower-cased.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Req {
pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers.iter().find(|(k, _)| *k == name).map(|(_, value)| value.as_str())
    }

pub fn has_query(&self, key: &str) -> bool {
        self.query.iter().any(|(k, _)| k == key)
    }

pub fn query_value(&self, key: &str) -> Option<&str> {
        self.query.iter().find(|(k, _)| k == key).map(|(_, value)| value.as_str())
    }

pub fn body_str(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }
}
