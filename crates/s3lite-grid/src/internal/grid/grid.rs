//! PORT OF go-src/internal/grid/grid.go (243 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::internal::grid::{connection, stream};
use crate::internal::grid::connection::{
    ContextDialer, DEFAULT_DIAL_TIMEOUT, MAX_DEADLINE, READ_BUFFER_SIZE, WRITE_BUFFER_SIZE, wsutil,
};
use crate::internal::grid::handlers::RemoteErr;
use crate::internal::grid::manager::{AuthFn, ROUTE_PATH};
use crate::internal::grid::wshandshake::{WsTarget, ws_client_handshake, ws_parse_url};
use crate::prelude::{Error, Result};
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use base64::Engine as _;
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
pub static ERR_DISCONNECTED: LazyLock<RemoteErr> = LazyLock::new(|| RemoteErr::from("remote disconnected"));

// If there is a queue, merge up to this many messages.
pub(crate) const MAX_MERGE_MESSAGES: usize = 50;

// clientPingInterval will ping the remote handler every 15 seconds.
// Clients disconnect when we exceed 2 intervals.
pub const CLIENT_PING_INTERVAL: Duration = Duration::from_secs(15);

// Deadline for single (non-streaming) requests to complete.
// Used if no deadline is provided on context.
pub const DEFAULT_SINGLE_REQUEST_TIMEOUT: Duration = Duration::from_mins(1);

// The byte buffer pool lives in s3lite-types (the type stems use it too); these are its Go names.
pub use s3lite_types::cmd::byte_pool::{get_byte_buffer, get_byte_buffer_cap, put_byte_buffer, BIGGER_BUF_MAX, BIGGER_BUF_MIN, DEFAULT_BUFFER_SIZE, MAX_BUFFER_SIZE, MIN_BUFFER_SIZE};

// readAllInto reads from r and appends to b until an error or EOF and returns the data it read.
// A successful call returns err == nil, not err == EOF. Because readAllInto is
// defined to read from src until EOF, it does not treat an EOF from Read
// as an error to be reported.
pub(crate) async fn read_all_into<S: tokio::io::AsyncRead + Unpin + Send>(mut bytes: Vec<u8>, reader: &mut wsutil::Reader<'_, S>, want: i64) -> Result<Vec<u8>> {
    let mut read = 0i64;
    loop {
        if bytes.len() == bytes.capacity() {
            // Add more capacity (let append pick how much).
            bytes.reserve(1);
        }
        let length = bytes.len();
        let cp = bytes.capacity();
        bytes.resize(cp, 0);
        let (n, error) = match reader.read_into(&mut bytes[length..cp]).await {
            Ok(n) => (n, None),
            Err(error) => (0, Some(error)),
        };
        bytes.truncate(length + n);
        if let Some(error) = error {
            return read_ended(bytes, error);
        }
        read += n as i64;
        if want >= 0 && read == want {
            // No need to read more...
            return Ok(bytes);
        }
    }
}

// The read ended with `err`: io.EOF ends the message (the reader reports it only at the end of the last frame, never
// before the announced length was read), anything else is a failure.
fn read_ended(bytes: Vec<u8>, err: std::io::Error) -> Result<Vec<u8>> {
    if !wsutil::is_eof(&err) {
        return Err(err.into());
    }
    Ok(bytes)
}

// The error a context that has ended (cancelled, or past its deadline) carries.
pub(crate) fn ended_with(ctx: &Ctx) -> Error {
    ctx.cause_err().expect("a context that has ended has a cause")
}

// getDeadline will truncate the deadline so it is at least 1ms and at most MaxDeadline.
pub(crate) fn get_deadline(duration: Duration) -> Duration {
    if duration < Duration::from_millis(1) {
        return Duration::ZERO;
    }
    if duration > MAX_DEADLINE {
        return MAX_DEADLINE;
    }
    duration
}

pub struct WriterWrapper {
    pub ch: tokio::sync::mpsc::Sender<Vec<u8>>,
    pub ctx: Ctx,
}

impl WriterWrapper {
    pub async fn write_from(&mut self, data: &[u8]) -> Result<usize> {
        let mut buffer = get_byte_buffer_cap(data.len());
        buffer.resize(data.len(), 0);
        buffer.copy_from_slice(data);
        tokio::select! {
            result = self.ch.send(buffer) => {
                match result {
                    Ok(()) => Ok(data.len()),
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

impl tokio::io::AsyncWrite for WriterWrapper {
    fn poll_write(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, data: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        use tokio::sync::mpsc::error::TrySendError;
        let this = self.get_mut();
        if this.ctx.err().is_some() {
            return std::task::Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::Other, "context canceled")));
        }
        let mut buffer = get_byte_buffer_cap(data.len());
        buffer.resize(data.len(), 0);
        buffer.copy_from_slice(data);
        match this.ch.try_send(buffer) {
            Ok(()) => std::task::Poll::Ready(Ok(data.len())),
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
pub fn writer_to_channel(ctx: Ctx, ch: tokio::sync::mpsc::Sender<Vec<u8>>) -> WriterWrapper {
    WriterWrapper { ch, ctx }
}

// bytesOrLength returns small (<=100b) byte slices as string, otherwise length.
pub(crate) fn bytes_or_length(bytes: &[u8]) -> String {
    if bytes.len() > 100 {
        return format!("{} bytes", bytes.len());
    }
    String::from_utf8_lossy(bytes).to_string()
}

// ConnDialer is a function that dials a connection to the given address.
// There should be no retries in this function,
// and should have a timeout of something like 2 seconds.
// The returned net.Conn should also have quick disconnect on errors.
// The net.Conn must support all features as described by the net.Conn interface.
pub(crate) type ConnDialer = Arc<dyn Fn(Ctx, String) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<NetConn>> + Send>> + Send + Sync>;

// ConnectWSWithRoutePath is like ConnectWS but with a custom grid route path.
pub fn connect_ws_with_route_path(dial: Option<ContextDialer>, auth: AuthFn, tls: Option<Arc<rustls::ClientConfig>>, route_path: &str) -> ConnDialer {
    let route_path = route_path.to_string();
    Arc::new(move |ctx: Ctx, remote: String| {
        let dial = dial.clone();
        let auth = auth.clone();
        let tls = tls.clone();
        let route_path = route_path.clone();
        Box::pin(async move {
            let mut to_dial = remote.replacen("http://", "ws://", 1);
            to_dial = to_dial.replacen("https://", "wss://", 1);
            to_dial += &route_path;

            // dialer := ws.DefaultDialer; ReadBufferSize / WriteBufferSize are the sizes of Go's bufio buffers (the
            // frame reader / writer here are unbuffered), Timeout = defaultDialTimeout, NetDial = dial, TLSConfig = tls.
            let _read_buffer_size = READ_BUFFER_SIZE;
            let _write_buffer_size = WRITE_BUFFER_SIZE;
            let header: Vec<(String, String)> = vec![
                ("Authorization".to_string(), format!("{}{}", "Bearer ", auth())),
                ("X-Minio-Time".to_string(), SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos().to_string()),
            ];
            let target = ws_parse_url(&to_dial)?;
            let options = WsDialOptions { dial, tls, timeout: DEFAULT_DIAL_TIMEOUT };
            ws_dial(ctx, options, &target, header).await
        }) as std::pin::Pin<Box<dyn std::future::Future<Output = Result<NetConn>> + Send>>
    })
}

// ConnectWS returns a function that dials a websocket connection to the given address.
// Route and auth are added to the connection.
pub fn connect_ws(dial: Option<ContextDialer>, auth: AuthFn, tls: Option<Arc<rustls::ClientConfig>>) -> ConnDialer {
    connect_ws_with_route_path(dial, auth, tls, ROUTE_PATH)
}

// wsDialTLS wraps a dialed stream in TLS for wss:// targets.
async fn ws_dial_tls(connection: NetConn, host: &str, config: Option<Arc<rustls::ClientConfig>>) -> Result<NetConn> {
    let config = match config {
        Some(value) => value,
        None => {
            let mut roots = rustls::RootCertStore::empty();
            for certificate in rustls_native_certs::load_native_certs().certs {
                let _ = roots.add(certificate);
            }
            Arc::new(rustls::ClientConfig::builder().with_root_certificates(roots).with_no_client_auth())
        }
    };
    let name = rustls::pki_types::ServerName::try_from(host.to_string()).map_err(|error| anyhow!("tls: invalid server name {host:?}: {error}"))?;
    let tls = tokio_rustls::TlsConnector::from(config).connect(name, connection).await.map_err(crate::internal::http::go_tls_connect_error)?;
    Ok(Box::new(tls))
}

// wsDial is gobwas `Dialer.Dial` as the grid configures it: Timeout (dial and handshake together), NetDial, TLSConfig
// and the extra handshake headers. The ctx cancels a dial in flight.
pub(crate) struct WsDialOptions {
    pub dial: Option<ContextDialer>,
    pub tls: Option<Arc<rustls::ClientConfig>>,
    pub timeout: Duration,
}

pub(crate) async fn ws_dial(ctx: Ctx, options: WsDialOptions, target: &WsTarget, header: Vec<(String, String)>) -> Result<NetConn> {
    tokio::select! {
        result = tokio::time::timeout(options.timeout, ws_connect(&ctx, &options, target, &header)) => match result {
            Ok(value) => value,
            Err(_) => Err(anyhow!("dial tcp {}: i/o timeout", target.address)),
        },
        _ = ctx.cancelled() => Err(ended_with(&ctx)),
    }
}

// Dials the target (TLS for wss://) and runs the websocket handshake.
async fn ws_connect(ctx: &Ctx, options: &WsDialOptions, target: &WsTarget, header: &[(String, String)]) -> Result<NetConn> {
    let connection: NetConn = match &options.dial {
        Some(value) => value
            .dial_context(ctx.clone(), "tcp".to_string(), target.address.clone())
            .await
            .map_err(|error| crate::internal::http::go_dial_error(&target.address, error))?,
        None => {
            let stream = tokio::net::TcpStream::connect(target.address.clone()).await?;
            let _ = stream.set_nodelay(true);
            Box::new(stream)
        }
    };
    let mut connection = if target.secure { ws_dial_tls(connection, &target.host, options.tls.clone()).await? } else { connection };
    ws_client_handshake(&mut connection, target, header).await?;
    Ok(connection)
}

// ValidateTokenFn must validate the token and return an error if it is invalid.

pub(crate) type ValidateTokenFn = Arc<dyn Fn(&str) -> Result<()> + Send + Sync>;
