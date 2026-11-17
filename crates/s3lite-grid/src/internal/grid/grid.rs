//! PORT OF go-src/internal/grid/grid.go (243 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::bpool;
use std::sync::LazyLock;

// Copyright (c) 2015-2023 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

// Package grid provides single-connection two-way grid communication.

// net.Conn equivalent used throughout the grid package.
pub trait NetConnTrait: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send> NetConnTrait for T {}
pub type NetConn = Box<dyn NetConnTrait>;

// ErrDisconnected is returned when the connection to the remote has been lost during the call.
pub static ErrDisconnected: LazyLock<RemoteErr> = LazyLock::new(|| RemoteErr::from("remote disconnected"));

// If there is a queue, merge up to this many messages.
pub const maxMergeMessages: usize = 50;

// clientPingInterval will ping the remote handler every 15 seconds.
// Clients disconnect when we exceed 2 intervals.
pub const clientPingInterval: Duration = Duration::from_secs(15);

// Deadline for single (non-streaming) requests to complete.
// Used if no deadline is provided on context.
pub const defaultSingleRequestTimeout: Duration = Duration::from_mins(1);

// The byte buffer pool lives in s3lite-types (the type stems use it too); these are its Go names.
pub use s3lite_types::cmd::byte_pool::{GetByteBuffer, GetByteBufferCap, PutByteBuffer, biggerBufMax, biggerBufMin, defaultBufferSize, maxBufferSize, minBufferSize};

// readAllInto reads from r and appends to b until an error or EOF and returns the data it read.
// A successful call returns err == nil, not err == EOF. Because readAllInto is
// defined to read from src until EOF, it does not treat an EOF from Read
// as an error to be reported.
pub async fn readAllInto<S: tokio::io::AsyncRead + Unpin + Send>(mut b: Vec<u8>, r: &mut wsutil::Reader<'_, S>, want: i64) -> Result<Vec<u8>> {
    let mut read = 0i64;
    loop {
        if b.len() == b.capacity() {
            // Add more capacity (let append pick how much).
            b.reserve(1);
        }
        let l = b.len();
        let cp = b.capacity();
        b.resize(cp, 0);
        let (n, err) = match r.Read(&mut b[l..cp]).await {
            Ok(n) => (n, None),
            Err(e) => (0, Some(e)),
        };
        b.truncate(l + n);
        if let Some(err) = err {
            return readEnded(b, err, read + n as i64, want);
        }
        read += n as i64;
        if want >= 0 && read == want {
            // No need to read more...
            return Ok(b);
        }
    }
}

// The read ended with `err`: io.EOF ends the message, but not before `want` bytes (when given) were read.
fn readEnded(b: Vec<u8>, err: std::io::Error, got: i64, want: i64) -> Result<Vec<u8>> {
    if !wsutil::IsEOF(&err) {
        return Err(err.into());
    }
    // errors.Is(err, io.EOF)
    if want >= 0 && got != want {
        return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into()); // io.ErrUnexpectedEOF
    }
    Ok(b)
}

// getDeadline will truncate the deadline so it is at least 1ms and at most MaxDeadline.
pub fn getDeadline(d: Duration) -> Duration {
    if d < Duration::from_millis(1) {
        return Duration::ZERO;
    }
    if d > MaxDeadline {
        return MaxDeadline;
    }
    d
}

pub struct writerWrapper {
    pub ch: tokio::sync::mpsc::Sender<Vec<u8>>,
    pub ctx: Ctx,
}

impl writerWrapper {
    pub async fn Write(&mut self, p: &[u8]) -> Result<usize> {
        let mut buf = GetByteBufferCap(p.len());
        buf.resize(p.len(), 0);
        buf.copy_from_slice(p);
        tokio::select! {
            r = self.ch.send(buf) => {
                match r {
                    Ok(()) => Ok(p.len()),
                    Err(_) => Err(anyhow!("channel closed")),
                }
            }
            _ = self.ctx.cancelled() => {
                // context.Cause(w.ctx)
                Err(anyhow!("context canceled"))
            }
        }
    }
}

impl tokio::io::AsyncWrite for writerWrapper {
    fn poll_write(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, p: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        use tokio::sync::mpsc::error::TrySendError;
        let this = self.get_mut();
        if this.ctx.err().is_some() {
            return std::task::Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::Other, "context canceled")));
        }
        let mut buf = GetByteBufferCap(p.len());
        buf.resize(p.len(), 0);
        buf.copy_from_slice(p);
        match this.ch.try_send(buf) {
            Ok(()) => std::task::Poll::Ready(Ok(p.len())),
            Err(TrySendError::Full(_)) => {
                // TODO(compile): no waker on a full bounded channel; yield and retry.
                cx.waker().wake_by_ref();
                std::task::Poll::Pending
            }
            Err(TrySendError::Closed(_)) => std::task::Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "channel closed"))),
        }
    }
    fn poll_flush(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
}

// WriterToChannel will return an io.Writer that writes to the given channel.
// The context both allows returning errors on writes and to ensure that
// this isn't abandoned if the channel is no longer being read from.
pub fn WriterToChannel(ctx: Ctx, ch: tokio::sync::mpsc::Sender<Vec<u8>>) -> writerWrapper {
    writerWrapper { ch, ctx }
}

// bytesOrLength returns small (<=100b) byte slices as string, otherwise length.
pub fn bytesOrLength(b: &[u8]) -> String {
    if b.len() > 100 {
        return format!("{} bytes", b.len());
    }
    String::from_utf8_lossy(b).to_string()
}

// ConnDialer is a function that dials a connection to the given address.
// There should be no retries in this function,
// and should have a timeout of something like 2 seconds.
// The returned net.Conn should also have quick disconnect on errors.
// The net.Conn must support all features as described by the net.Conn interface.
pub type ConnDialer = Arc<dyn Fn(Ctx, String) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<NetConn>> + Send>> + Send + Sync>;

// ConnectWSWithRoutePath is like ConnectWS but with a custom grid route path.
pub fn ConnectWSWithRoutePath(dial: Option<ContextDialer>, auth: AuthFn, tls: Option<Arc<rustls::ClientConfig>>, routePath: &str) -> ConnDialer {
    let routePath = routePath.to_string();
    Arc::new(move |ctx: Ctx, remote: String| {
        let dial = dial.clone();
        let auth = auth.clone();
        let tls = tls.clone();
        let routePath = routePath.clone();
        Box::pin(async move {
            let mut toDial = remote.replacen("http://", "ws://", 1);
            toDial = toDial.replacen("https://", "wss://", 1);
            toDial += &routePath;

            // dialer := ws.DefaultDialer; ReadBufferSize / WriteBufferSize are the sizes of Go's bufio buffers (the
            // frame reader / writer here are unbuffered), Timeout = defaultDialTimeout, NetDial = dial, TLSConfig = tls.
            let _readBufferSize = readBufferSize;
            let _writeBufferSize = writeBufferSize;
            let header: Vec<(String, String)> = vec![
                ("Authorization".to_string(), format!("{}{}", "Bearer ", auth())),
                ("X-Minio-Time".to_string(), SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos().to_string()),
            ];
            let target = wsParseURL(&toDial)?;
            let o = wsDialOptions { dial, tls, timeout: defaultDialTimeout };
            wsDial(ctx, o, &target, header).await
        }) as std::pin::Pin<Box<dyn std::future::Future<Output = Result<NetConn>> + Send>>
    })
}

// ConnectWS returns a function that dials a websocket connection to the given address.
// Route and auth are added to the connection.
pub fn ConnectWS(dial: Option<ContextDialer>, auth: AuthFn, tls: Option<Arc<rustls::ClientConfig>>) -> ConnDialer {
    ConnectWSWithRoutePath(dial, auth, tls, RoutePath)
}

// wsDialTLS wraps a dialed stream in TLS for wss:// targets.
async fn wsDialTLS(conn: NetConn, host: &str, cfg: Option<Arc<rustls::ClientConfig>>) -> Result<NetConn> {
    let cfg = match cfg {
        Some(c) => c,
        None => {
            let mut roots = rustls::RootCertStore::empty();
            for c in rustls_native_certs::load_native_certs().certs {
                let _ = roots.add(c);
            }
            Arc::new(rustls::ClientConfig::builder().with_root_certificates(roots).with_no_client_auth())
        }
    };
    let name = rustls::pki_types::ServerName::try_from(host.to_string()).map_err(|e| anyhow!("tls: invalid server name {host:?}: {e}"))?;
    let tls = tokio_rustls::TlsConnector::from(cfg).connect(name, conn).await.map_err(crate::internal::http::goTlsConnectError)?;
    Ok(Box::new(tls))
}

// wsDial is gobwas `Dialer.Dial` as the grid configures it: Timeout (dial and handshake together), NetDial, TLSConfig
// and the extra handshake headers. The ctx cancels a dial in flight.
pub struct wsDialOptions {
    pub dial: Option<ContextDialer>,
    pub tls: Option<Arc<rustls::ClientConfig>>,
    pub timeout: Duration,
}

pub async fn wsDial(ctx: Ctx, o: wsDialOptions, target: &wsTarget, header: Vec<(String, String)>) -> Result<NetConn> {
    tokio::select! {
        r = tokio::time::timeout(o.timeout, wsConnect(&ctx, &o, target, &header)) => match r {
            Ok(r) => r,
            Err(_) => Err(anyhow!("dial tcp {}: i/o timeout", target.address)),
        },
        _ = ctx.cancelled() => Err(ctx.cause_err().unwrap_or_else(|| anyhow::anyhow!("context canceled"))),
    }
}

// Dials the target (TLS for wss://) and runs the websocket handshake.
async fn wsConnect(ctx: &Ctx, o: &wsDialOptions, target: &wsTarget, header: &[(String, String)]) -> Result<NetConn> {
    let conn: NetConn = match &o.dial {
        Some(d) => d
            .DialContext(ctx.clone(), "tcp".to_string(), target.address.clone())
            .await
            .map_err(|e| crate::internal::http::goDialError(&target.address, e))?,
        None => {
            let s = tokio::net::TcpStream::connect(target.address.clone()).await?;
            let _ = s.set_nodelay(true);
            Box::new(s)
        }
    };
    let mut conn = if target.secure { wsDialTLS(conn, &target.host, o.tls.clone()).await? } else { conn };
    wsClientHandshake(&mut conn, target, header).await?;
    Ok(conn)
}

// ValidateTokenFn must validate the token and return an error if it is invalid.

pub type ValidateTokenFn = Arc<dyn Fn(&str) -> Result<()> + Send + Sync>;
