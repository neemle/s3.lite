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
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use anyhow::{anyhow, Error, Result};
use base64::Engine;
use std::collections::HashMap;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

// RFC 6455 section 1.3.
pub const wsGUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

// Length of a base64 encoded 16 byte nonce.
pub const wsNonceSize: usize = 24;

// Upper bound for a handshake response head (gobwas reads through a bufio.Reader and has no explicit limit; this
// only protects against a peer that never terminates the head).
const wsMaxHeadSize: usize = 64 << 10;

// wsAcceptKey is the Sec-WebSocket-Accept value for the given Sec-WebSocket-Key.
pub fn wsAcceptKey(key: &str) -> String {
    use sha1::{Digest, Sha1};
    let mut h = Sha1::new();
    h.update(key.as_bytes());
    h.update(wsGUID.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(h.finalize())
}

// wsNewKey returns a fresh Sec-WebSocket-Key.
pub fn wsNewKey() -> String {
    let nonce: [u8; 16] = rand::random();
    base64::engine::general_purpose::STANDARD.encode(nonce)
}

// ---------------------------------------------------------------------------
// client
// ---------------------------------------------------------------------------

// wsTarget is a parsed ws:// or wss:// URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct wsTarget {
    pub secure: bool,
    // host name or IP literal (IPv6 without brackets), used for TLS server name verification.
    pub host: String,
    // address to dial: host:port with the default port filled in.
    pub address: String,
    // value of the Host header (the authority as written in the URL).
    pub hostHeader: String,
    // path and query for the request line.
    pub requestURI: String,
}

pub fn wsParseURL(raw: &str) -> Result<wsTarget> {
    let u = url::Url::parse(raw).map_err(|e| anyhow!("ws: invalid url {:?}: {}", raw, e))?;
    let secure = match u.scheme() {
        "ws" => false,
        "wss" => true,
        s => return Err(anyhow!("ws: unsupported scheme {:?}", s)),
    };
    let host = match u.host() {
        Some(url::Host::Domain(d)) => d.to_string(),
        Some(url::Host::Ipv4(a)) => a.to_string(),
        Some(url::Host::Ipv6(a)) => a.to_string(),
        None => return Err(anyhow!("ws: missing host in {:?}", raw)),
    };
    let port = u.port_or_known_default().unwrap_or(if secure { 443 } else { 80 });
    let address = if host.contains(':') { format!("[{}]:{}", host, port) } else { format!("{}:{}", host, port) };
    let hostBracketed = if host.contains(':') { format!("[{}]", host) } else { host.clone() };
    let hostHeader = match u.port() {
        Some(p) => format!("{}:{}", hostBracketed, p),
        None => hostBracketed,
    };
    let mut requestURI = u.path().to_string();
    if requestURI.is_empty() {
        requestURI = "/".to_string();
    }
    if let Some(q) = u.query() {
        requestURI.push('?');
        requestURI.push_str(q);
    }
    Ok(wsTarget { secure, host, address, hostHeader, requestURI })
}

// wsClientRequest renders the opening handshake request.
pub fn wsClientRequest(t: &wsTarget, key: &str, header: &[(String, String)]) -> Vec<u8> {
    let mut b = String::with_capacity(256);
    b.push_str("GET ");
    b.push_str(&t.requestURI);
    b.push_str(" HTTP/1.1\r\nHost: ");
    b.push_str(&t.hostHeader);
    b.push_str("\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: ");
    b.push_str(key);
    b.push_str("\r\nSec-WebSocket-Version: 13\r\n");
    for (k, v) in header {
        b.push_str(k);
        b.push_str(": ");
        b.push_str(v);
        b.push_str("\r\n");
    }
    b.push_str("\r\n");
    b.into_bytes()
}

// wsResponseHead is a parsed HTTP response head.
#[derive(Debug)]
pub struct wsResponseHead {
    pub status: u16,
    pub header: Vec<(String, String)>,
}

impl wsResponseHead {
    pub fn Get(&self, name: &str) -> Option<&str> {
        self.header.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

pub fn wsParseResponseHead(head: &[u8]) -> Result<wsResponseHead> {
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
    for l in lines {
        if l.is_empty() {
            continue;
        }
        match l.split_once(':') {
            Some((k, v)) => header.push((k.trim().to_string(), v.trim().to_string())),
            None => return Err(anyhow!("ws: malformed HTTP response header")),
        }
    }
    Ok(wsResponseHead { status, header })
}

// wsHeaderHasToken reports whether a comma separated header value contains token (case insensitive).
pub fn wsHeaderHasToken(v: &str, token: &str) -> bool {
    v.split(',').any(|t| t.trim().eq_ignore_ascii_case(token))
}

// wsCheckResponse validates the server's reply to the opening handshake.
pub fn wsCheckResponse(h: &wsResponseHead, key: &str) -> Result<()> {
    if h.status != 101 {
        return Err(anyhow!("unexpected HTTP response status: {}", h.status));
    }
    match h.Get("Upgrade") {
        Some(v) if v.eq_ignore_ascii_case("websocket") => {}
        _ => return Err(anyhow!("ws: bad Upgrade header in handshake response")),
    }
    match h.Get("Connection") {
        Some(v) if wsHeaderHasToken(v, "upgrade") => {}
        _ => return Err(anyhow!("ws: bad Connection header in handshake response")),
    }
    match h.Get("Sec-WebSocket-Accept") {
        Some(v) if v == wsAcceptKey(key) => {}
        _ => return Err(anyhow!("ws: bad Sec-WebSocket-Accept in handshake response")),
    }
    Ok(())
}

// wsClientHandshake performs the opening handshake on an established stream. The response head is read one byte at a
// time so no byte that belongs to the first websocket frame is consumed (the server cannot send one before it has
// seen our connect message, but a faithful reader must not depend on it).
pub async fn wsClientHandshake<S: AsyncRead + AsyncWrite + Unpin>(s: &mut S, t: &wsTarget, header: &[(String, String)]) -> Result<()> {
    let key = wsNewKey();
    s.write_all(&wsClientRequest(t, &key, header)).await?;
    s.flush().await?;
    let mut head: Vec<u8> = Vec::with_capacity(256);
    let mut one = [0u8; 1];
    loop {
        s.read_exact(&mut one).await?;
        head.push(one[0]);
        if head.len() >= 4 && &head[head.len() - 4..] == b"\r\n\r\n" {
            break;
        }
        if head.len() > wsMaxHeadSize {
            return Err(anyhow!("ws: handshake response too large"));
        }
    }
    let resp = wsParseResponseHead(&head[..head.len() - 4])?;
    wsCheckResponse(&resp, &key)
}

// ---------------------------------------------------------------------------
// server
// ---------------------------------------------------------------------------

// wsHandshakeError is a rejected upgrade: the status gobwas replies with and the headers it adds.
#[derive(Debug, Clone)]
pub struct wsHandshakeError {
    pub status: u16,
    pub reason: &'static str,
    pub header: Vec<(String, String)>,
}

impl std::fmt::Display for wsHandshakeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.reason)
    }
}

impl std::error::Error for wsHandshakeError {}

fn wsReject(status: u16, reason: &'static str) -> wsHandshakeError {
    wsHandshakeError { status, reason, header: vec![] }
}

fn wsHeaderGet<'a>(h: &'a HashMap<String, String>, name: &str) -> Option<&'a str> {
    if let Some(v) = h.get(name) {
        return Some(v.as_str());
    }
    h.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

// wsServerHandshake checks an upgrade request the way gobwas `HTTPUpgrader.Upgrade` does (same checks, same order,
// same status codes) and returns the Sec-WebSocket-Accept value on success.
pub fn wsServerHandshake(method: &str, protoMajor: i32, protoMinor: i32, host: &str, header: &HashMap<String, String>) -> std::result::Result<String, wsHandshakeError> {
    if method != "GET" {
        return Err(wsReject(405, "handshake error: bad HTTP request method"));
    }
    if protoMajor < 1 || (protoMajor == 1 && protoMinor < 1) {
        return Err(wsReject(400, "handshake error: bad HTTP protocol version"));
    }
    if host.is_empty() && wsHeaderGet(header, "Host").unwrap_or("").is_empty() {
        return Err(wsReject(400, "handshake error: bad \"Host\" header"));
    }
    match wsHeaderGet(header, "Upgrade") {
        Some(v) if v.eq_ignore_ascii_case("websocket") => {}
        _ => return Err(wsReject(400, "handshake error: bad \"Upgrade\" header")),
    }
    match wsHeaderGet(header, "Connection") {
        Some(v) if wsHeaderHasToken(v, "upgrade") => {}
        _ => return Err(wsReject(400, "handshake error: bad \"Connection\" header")),
    }
    let key = match wsHeaderGet(header, "Sec-WebSocket-Key") {
        Some(k) if k.len() == wsNonceSize => k,
        _ => return Err(wsReject(400, "handshake error: bad \"Sec-WebSocket-Key\" header")),
    };
    match wsHeaderGet(header, "Sec-WebSocket-Version") {
        Some("13") => {}
        _ => {
            let mut e = wsReject(426, "handshake error: unsupported protocol version");
            e.header.push(("Sec-WebSocket-Version".to_string(), "13".to_string()));
            return Err(e);
        }
    }
    Ok(wsAcceptKey(key))
}

// wsServerResponseHeaders are the headers of the 101 reply.
pub fn wsServerResponseHeaders(accept: &str) -> Vec<(String, String)> {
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
    fn poll_read(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let pos = this.prefix.position() as usize;
        let data = this.prefix.get_ref();
        if pos < data.len() {
            let n = std::cmp::min(buf.remaining(), data.len() - pos);
            buf.put_slice(&data[pos..pos + n]);
            this.prefix.set_position((pos + n) as u64);
            return std::task::Poll::Ready(Ok(()));
        }
        std::pin::Pin::new(&mut this.inner).poll_read(cx, buf)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for PrefixedConn<S> {
    fn poll_write(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_write(cx, buf)
    }
    fn poll_flush(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }
    fn poll_shutdown(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}
