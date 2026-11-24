use crate::internal::http::dial_dnscache::Conn;
use hyper_util::client::legacy::connect::{Connected, Connection};

// transportConn - a dialed (and TLS wrapped) connection with what the pool needs to know about it.
pub(crate) struct TransportConn {
    pub(super) io: hyper_util::rt::TokioIo<Conn>,
    pub(super) via_proxy: bool,  // plain http through a forward proxy: absolute-form request line
    pub(super) negotiated_h2: bool, // ALPN selected h2
}

impl hyper::rt::Read for TransportConn {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: hyper::rt::ReadBufCursor<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.io).poll_read(cx, buffer)
    }
}

impl hyper::rt::Write for TransportConn {
    fn poll_write(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.io).poll_write(cx, buffer)
    }
    fn poll_flush(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.io).poll_flush(cx)
    }
    fn poll_shutdown(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.io).poll_shutdown(cx)
    }
    fn is_write_vectored(&self) -> bool {
        self.io.is_write_vectored()
    }
    fn poll_write_vectored(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, bufs: &[std::io::IoSlice<'_>]) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.io).poll_write_vectored(cx, bufs)
    }
}

impl Connection for TransportConn {
    fn connected(&self) -> Connected {
        let mut connected = Connected::new();
        if self.via_proxy {
            connected = connected.proxy(true);
        }
        if self.negotiated_h2 {
            connected = connected.negotiated_h2();
        }
        connected
    }
}

#[cfg(test)]
mod tests;
