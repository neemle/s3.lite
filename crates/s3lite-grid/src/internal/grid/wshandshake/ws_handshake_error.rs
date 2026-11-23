use anyhow::{Result, anyhow};
use base64::Engine;
use std::collections::HashMap;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

// ---------------------------------------------------------------------------
// server
// ---------------------------------------------------------------------------

// wsHandshakeError is a rejected upgrade: the status gobwas replies with and the headers it adds.
#[derive(Debug, Clone)]
pub struct WsHandshakeError {
    pub status: u16,
    pub reason: &'static str,
    pub header: Vec<(String, String)>,
}

impl std::fmt::Display for WsHandshakeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.reason)
    }
}

impl std::error::Error for WsHandshakeError {}
