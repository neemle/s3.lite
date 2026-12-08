//! The opening handshake of a dialled websocket when the socket breaks before the server answers: the request cannot be
//! written, or cannot be flushed, and the dial fails with the error of the socket.
use crate::internal::grid::*;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// A socket that takes writes or flushes only as far as the test lets it.
struct Socket {
    fail_write: bool,
    fail_flush: bool,
}

impl AsyncRead for Socket {
    fn poll_read(self: Pin<&mut Self>, _cx: &mut Context<'_>, _buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Socket {
    fn poll_write(self: Pin<&mut Self>, _cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        if self.fail_write {
            return Poll::Ready(Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe)));
        }
        Poll::Ready(Ok(buf.len()))
    }
    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        if self.fail_flush {
            return Poll::Ready(Err(std::io::Error::from(std::io::ErrorKind::ConnectionReset)));
        }
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

fn kind_of(error: &anyhow::Error) -> std::io::ErrorKind {
    error.downcast_ref::<std::io::Error>().expect("the error of the socket").kind()
}

#[tokio::test]
async fn a_socket_that_breaks_while_the_upgrade_is_written_or_flushed_fails_the_dial() {
    let target = ws_parse_url("ws://peer:9000/s3lite/grid/v1").unwrap();
    let mut unwritable: NetConn = Box::new(Socket { fail_write: true, fail_flush: false });
    let error = ws_client_handshake(&mut unwritable, &target, &[]).await.unwrap_err();
    assert_eq!(kind_of(&error), std::io::ErrorKind::BrokenPipe);
    let mut unflushable: NetConn = Box::new(Socket { fail_write: false, fail_flush: true });
    let error = ws_client_handshake(&mut unflushable, &target, &[]).await.unwrap_err();
    assert_eq!(kind_of(&error), std::io::ErrorKind::ConnectionReset);
    // a socket that takes the request and then ends before the answer: the dial fails at reading
    let mut silent: NetConn = Box::new(Socket { fail_write: false, fail_flush: false });
    let error = ws_client_handshake(&mut silent, &target, &[]).await.unwrap_err();
    assert_eq!(kind_of(&error), std::io::ErrorKind::UnexpectedEof);
}
