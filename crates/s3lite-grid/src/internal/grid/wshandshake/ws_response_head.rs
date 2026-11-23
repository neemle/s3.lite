use anyhow::{Result, anyhow};
use base64::Engine;
use std::collections::HashMap;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

// wsResponseHead is a parsed HTTP response head.
#[derive(Debug)]
pub struct WsResponseHead {
    pub status: u16,
    pub header: Vec<(String, String)>,
}

impl WsResponseHead {
pub fn get_value(&self, name: &str) -> Option<&str> {
        self.header.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }
}
