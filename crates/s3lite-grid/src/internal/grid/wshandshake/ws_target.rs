use anyhow::{Result, anyhow};
use base64::Engine;
use std::collections::HashMap;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

// ---------------------------------------------------------------------------
// client
// ---------------------------------------------------------------------------

// wsTarget is a parsed ws:// or wss:// URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WsTarget {
    pub secure: bool,
    // host name or IP literal (IPv6 without brackets), used for TLS server name verification.
    pub host: String,
    // address to dial: host:port with the default port filled in.
    pub address: String,
    // value of the Host header (the authority as written in the URL).
    pub host_header: String,
    // path and query for the request line.
    pub request_uri: String,
}
