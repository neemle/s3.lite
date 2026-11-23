//! Protocol switches: a handler that answered `101 Switching Protocols` takes the connection over.
use crate::prelude::Arc;
use crate::internal::http::dial_dnscache::Conn;
use s3lite_ctx::Ctx;
use base64::Engine as _;
use http_body_util::BodyExt as _;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// Async byte stream of a connection that was taken over from the HTTP server.
pub trait UpgradedIo: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> UpgradedIo for T {}

/// A connection handed over after a protocol switch: the stream, and the bytes the server had already read from it
/// past the request head.
pub struct UpgradedConn {
    pub io: Box<dyn UpgradedIo>,
    pub buffered: Vec<u8>,
}

/// The slot a handler arms (`ConnMeta::take_upgrade`) and the connection loop fills once hyper let go of the transport.
pub(super) type UpgradeSlot = Arc<parking_lot::Mutex<Option<tokio::sync::oneshot::Sender<UpgradedConn>>>>;

/// A connection a handler took over: dropping it ends the connection's context.
pub(super) struct UpgradedIoAdapter {
    pub inner: Conn,
    pub cancel: Option<Ctx>,
}

impl Drop for UpgradedIoAdapter {
    fn drop(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel.cancel();
        }
    }
}

impl AsyncRead for UpgradedIoAdapter {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buffer)
    }
}

impl AsyncWrite for UpgradedIoAdapter {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &[u8]) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buffer)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}
