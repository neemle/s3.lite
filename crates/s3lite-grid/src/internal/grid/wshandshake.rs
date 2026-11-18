//! Websocket opening handshake (RFC 6455 section 4) as github.com/gobwas/ws does it for the grid:
//! `ws.Dialer.Dial` on the client and `ws.UpgradeHTTP` / `HTTPUpgrader.Upgrade` on the server.
//!
//! This is the transport shim ("vendor websocket"): no websocket crate is used, the frame layer lives in
//! `connection::part_01_grid_err::ws` / `part_02_wsutil::wsutil` (ported from gobwas/ws) and only the HTTP/1.1
//! upgrade exchange is implemented here on top of `sha1` and `base64`, which were already dependencies.
//!
//! Client request (gobwas `writeHandshakeRequest`, header order as gobwas writes it):
//! ```text
//! GET /minio/grid/v1 HTTP/1.1
//! Host: node1:9000
//! Upgrade: websocket
//! Connection: Upgrade
//! Sec-WebSocket-Key: <base64 of 16 random bytes>
//! Sec-WebSocket-Version: 13
//! Authorization: Bearer <jwt>
//! X-Minio-Time: <unix nanoseconds>
//! ```
//! Server reply: `101 Switching Protocols` with `Upgrade: websocket`, `Connection: Upgrade` and
//! `Sec-WebSocket-Accept: base64(sha1(key + GUID))`. Error replies are the ones gobwas picks (405, 400, 426).
#![warn(unused_must_use)]
use anyhow::{anyhow, Result};
use base64::Engine;
use std::collections::HashMap;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

// RFC 6455 section 1.3.
pub(crate) const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

// Length of a base64 encoded 16 byte nonce.
pub const WS_NONCE_SIZE: usize = 24;

// Upper bound for a handshake response head (gobwas reads through a bufio.Reader and has no explicit limit; this
// only protects against a peer that never terminates the head).
const WS_MAX_HEAD_SIZE: usize = 64 << 10;

// wsAcceptKey is the Sec-WebSocket-Accept value for the given Sec-WebSocket-Key.
pub fn ws_accept_key(key: &str) -> String {
    use sha1::{Digest, Sha1};
    let mut hasher = Sha1::new();
    hasher.update(key.as_bytes());
    hasher.update(WS_GUID.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(hasher.finalize())
}

// wsNewKey returns a fresh Sec-WebSocket-Key.
pub fn ws_new_key() -> String {
    let nonce: [u8; 16] = rand::random();
    base64::engine::general_purpose::STANDARD.encode(nonce)
}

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

pub fn ws_parse_url(raw: &str) -> Result<WsTarget> {
    let url = url::Url::parse(raw).map_err(|error| anyhow!("ws: invalid url {raw:?}: {error}"))?;
    let secure = match url.scheme() {
        "ws" => false,
        "wss" => true,
        other => return Err(anyhow!("ws: unsupported scheme {other:?}")),
    };
    let host = match url.host() {
        Some(url::Host::Domain(domain)) => domain.to_string(),
        Some(url::Host::Ipv4(address)) => address.to_string(),
        Some(url::Host::Ipv6(address)) => address.to_string(),
        None => return Err(anyhow!("ws: missing host in {raw:?}")),
    };
    let port = url.port_or_known_default().unwrap_or(if secure { 443 } else { 80 });
    let address = if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") };
    let host_bracketed = if host.contains(':') { format!("[{host}]") } else { host.clone() };
    let host_header = match url.port() {
        Some(port) => format!("{host_bracketed}:{port}"),
        None => host_bracketed,
    };
    let mut request_uri = url.path().to_string();
    if request_uri.is_empty() {
        request_uri = "/".to_string();
    }
    if let Some(query) = url.query() {
        request_uri.push('?');
        request_uri.push_str(query);
    }
    Ok(WsTarget { secure, host, address, host_header, request_uri })
}

// wsClientRequest renders the opening handshake request.
pub fn ws_client_request(target: &WsTarget, key: &str, header: &[(String, String)]) -> Vec<u8> {
    let mut request = String::with_capacity(256);
    request.push_str("GET ");
    request.push_str(&target.request_uri);
    request.push_str(" HTTP/1.1\r\nHost: ");
    request.push_str(&target.host_header);
    request.push_str("\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: ");
    request.push_str(key);
    request.push_str("\r\nSec-WebSocket-Version: 13\r\n");
    for (k, value) in header {
        request.push_str(k);
        request.push_str(": ");
        request.push_str(value);
        request.push_str("\r\n");
    }
    request.push_str("\r\n");
    request.into_bytes()
}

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

pub fn ws_parse_response_head(head: &[u8]) -> Result<WsResponseHead> {
    let text = std::str::from_utf8(head).map_err(|_| anyhow!("ws: malformed HTTP response"))?;
    let mut lines = text.split("\r\n");
    let status_line = lines.next().ok_or_else(|| anyhow!("ws: malformed HTTP response"))?;
    // HTTP/1.1 101 Switching Protocols
    let mut parts = status_line.splitn(3, ' ');
    let proto = parts.next().unwrap_or("");
    let code = parts.next().unwrap_or("");
    if !proto.starts_with("HTTP/1.") {
        return Err(anyhow!("ws: malformed HTTP response"));
    }
    // gobwas Dialer.Upgrade: only HTTP/1.1 answers an upgrade (what a TLS server says to a plain HTTP client is HTTP/1.0).
    if proto != "HTTP/1.1" {
        return Err(anyhow!("handshake error: bad HTTP protocol version"));
    }
    let status: u16 = code.parse().map_err(|_| anyhow!("ws: malformed HTTP response"))?;
    let mut header = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        match line.split_once(':') {
            Some((k, value)) => header.push((k.trim().to_string(), value.trim().to_string())),
            None => return Err(anyhow!("ws: malformed HTTP response header")),
        }
    }
    Ok(WsResponseHead { status, header })
}

// wsHeaderHasToken reports whether a comma separated header value contains token (case insensitive).
pub(crate) fn ws_header_has_token(value: &str, token: &str) -> bool {
    value.split(',').any(|candidate| candidate.trim().eq_ignore_ascii_case(token))
}

// wsCheckResponse validates the server's reply to the opening handshake.
pub fn ws_check_response(head: &WsResponseHead, key: &str) -> Result<()> {
    if head.status != 101 {
        return Err(anyhow!("unexpected HTTP response status: {}", head.status));
    }
    match head.get_value("Upgrade") {
        Some(value) if value.eq_ignore_ascii_case("websocket") => {}
        _ => return Err(anyhow!("ws: bad Upgrade header in handshake response")),
    }
    match head.get_value("Connection") {
        Some(value) if ws_header_has_token(value, "upgrade") => {}
        _ => return Err(anyhow!("ws: bad Connection header in handshake response")),
    }
    match head.get_value("Sec-WebSocket-Accept") {
        Some(value) if value == ws_accept_key(key) => {}
        _ => return Err(anyhow!("ws: bad Sec-WebSocket-Accept in handshake response")),
    }
    Ok(())
}

// wsClientHandshake performs the opening handshake on an established stream. The response head is read one byte at a
// time so no byte that belongs to the first websocket frame is consumed (the server cannot send one before it has
// seen our connect message, but a faithful reader must not depend on it).
pub(crate) async fn ws_client_handshake<S: AsyncRead + AsyncWrite + Unpin>(stream: &mut S, target: &WsTarget, header: &[(String, String)]) -> Result<()> {
    let key = ws_new_key();
    stream.write_all(&ws_client_request(target, &key, header)).await?;
    stream.flush().await?;
    let mut head: Vec<u8> = Vec::with_capacity(256);
    let mut one = [0u8; 1];
    loop {
        stream.read_exact(&mut one).await?;
        head.push(one[0]);
        if head.len() >= 4 && &head[head.len() - 4..] == b"\r\n\r\n" {
            break;
        }
        if head.len() > WS_MAX_HEAD_SIZE {
            return Err(anyhow!("ws: handshake response too large"));
        }
    }
    let response = ws_parse_response_head(&head[..head.len() - 4])?;
    ws_check_response(&response, &key)
}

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

fn ws_reject(status: u16, reason: &'static str) -> WsHandshakeError {
    WsHandshakeError { status, reason, header: vec![] }
}

fn ws_header_get<'a>(headers: &'a HashMap<String, String>, name: &str) -> Option<&'a str> {
    if let Some(value) = headers.get(name) {
        return Some(value.as_str());
    }
    headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
}

// wsServerHandshake checks an upgrade request the way gobwas `HTTPUpgrader.Upgrade` does (same checks, same order,
// same status codes) and returns the Sec-WebSocket-Accept value on success.
pub fn ws_server_handshake(method: &str, proto_major: i32, proto_minor: i32, host: &str, header: &HashMap<String, String>) -> std::result::Result<String, WsHandshakeError> {
    if method != "GET" {
        return Err(ws_reject(405, "handshake error: bad HTTP request method"));
    }
    if proto_major < 1 || (proto_major == 1 && proto_minor < 1) {
        return Err(ws_reject(400, "handshake error: bad HTTP protocol version"));
    }
    if host.is_empty() && ws_header_get(header, "Host").unwrap_or("").is_empty() {
        return Err(ws_reject(400, "handshake error: bad \"Host\" header"));
    }
    match ws_header_get(header, "Upgrade") {
        Some(value) if value.eq_ignore_ascii_case("websocket") => {}
        _ => return Err(ws_reject(400, "handshake error: bad \"Upgrade\" header")),
    }
    match ws_header_get(header, "Connection") {
        Some(value) if ws_header_has_token(value, "upgrade") => {}
        _ => return Err(ws_reject(400, "handshake error: bad \"Connection\" header")),
    }
    let key = match ws_header_get(header, "Sec-WebSocket-Key") {
        Some(k) if k.len() == WS_NONCE_SIZE => k,
        _ => return Err(ws_reject(400, "handshake error: bad \"Sec-WebSocket-Key\" header")),
    };
    match ws_header_get(header, "Sec-WebSocket-Version") {
        Some("13") => {}
        _ => {
            let mut rejection = ws_reject(426, "handshake error: unsupported protocol version");
            rejection.header.push(("Sec-WebSocket-Version".to_string(), "13".to_string()));
            return Err(rejection);
        }
    }
    Ok(ws_accept_key(key))
}

// wsServerResponseHeaders are the headers of the 101 reply.
pub fn ws_server_response_headers(accept: &str) -> Vec<(String, String)> {
    vec![
        ("Upgrade".to_string(), "websocket".to_string()),
        ("Connection".to_string(), "Upgrade".to_string()),
        ("Sec-WebSocket-Accept".to_string(), accept.to_string()),
    ]
}

// ---------------------------------------------------------------------------
// bytes read past the request head
// ---------------------------------------------------------------------------

// PrefixedConn replays bytes that were already read from a connection before it was handed over.
pub struct PrefixedConn<S> {
    pub prefix: std::io::Cursor<Vec<u8>>,
    pub inner: S,
}

impl<S> PrefixedConn<S> {
    pub fn new(prefix: Vec<u8>, inner: S) -> PrefixedConn<S> {
        PrefixedConn { prefix: std::io::Cursor::new(prefix), inner }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for PrefixedConn<S> {
    fn poll_read(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let pos = this.prefix.position() as usize;
        let data = this.prefix.get_ref();
        if pos < data.len() {
            let n = std::cmp::min(buffer.remaining(), data.len() - pos);
            buffer.put_slice(&data[pos..pos + n]);
            this.prefix.set_position((pos + n) as u64);
            return std::task::Poll::Ready(Ok(()));
        }
        std::pin::Pin::new(&mut this.inner).poll_read(cx, buffer)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for PrefixedConn<S> {
    fn poll_write(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_write(cx, buffer)
    }
    fn poll_flush(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }
    fn poll_shutdown(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}
