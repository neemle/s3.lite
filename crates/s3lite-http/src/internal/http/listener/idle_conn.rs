use crate::internal::http::dial_dnscache::Conn;
use crate::internal::http::dial_linux::set_tcp_parameters_fn;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use crate::internal::http::listener::raw_listen::idle_timed_out;
use crate::internal::http::listener::idle_state::IdleState;
use crate::internal::http::listener::idle_handle::IdleHandle;

// IdleConn - async stand-in for deadlineconn.DeadlineConn on accepted connections: a read (write) that
// makes no progress for the configured idle timeout fails with TimedOut; progress re-arms the timer, except
// in strict read mode where the deadline stays absolute until the mode is changed.
pub struct IdleConn {
    pub(super) inner: Conn,
    pub(super) state: Arc<IdleState>,
    pub(super) read_sleep: Option<std::pin::Pin<Box<tokio::time::Sleep>>>,
    pub(super) write_sleep: Option<std::pin::Pin<Box<tokio::time::Sleep>>>,
}

impl IdleConn {
pub fn new(inner: Conn, read_deadline: Duration, write_deadline: Duration) -> IdleConn {
        use std::sync::atomic::{AtomicBool, AtomicU64};
        IdleConn {
            inner,
            state: Arc::new(IdleState {
                read_deadline_strict: AtomicBool::new(false),
                reset_read: AtomicBool::new(false),
                strict_read_ns: AtomicU64::new(read_deadline.as_nanos() as u64),
                read_ns: AtomicU64::new(read_deadline.as_nanos() as u64),
                write_ns: AtomicU64::new(write_deadline.as_nanos() as u64),
            }),
            read_sleep: None,
            write_sleep: None,
        }
    }

pub fn handle(&self) -> IdleHandle {
        IdleHandle(self.state.clone())
    }

// SetReadDeadlineStrict controls whether idle renewal may extend an explicit deadline.
    pub fn set_read_deadline_strict(&self, strict: bool) {
        self.handle().set_read_deadline_strict(strict)
    }
}

impl tokio::io::AsyncRead for IdleConn {
    fn poll_read(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        use std::sync::atomic::Ordering::SeqCst;
        let this = self.get_mut();
        if this.state.reset_read.swap(false, SeqCst) {
            this.read_sleep = None; // the mode changed: the old deadline no longer applies
        }
        let strict = this.state.read_deadline_strict.load(SeqCst);
        match std::pin::Pin::new(&mut this.inner).poll_read(cx, buffer) {
            std::task::Poll::Ready(result) => {
                if !strict || result.is_err() {
                    this.read_sleep = None;
                }
                std::task::Poll::Ready(result)
            }
            std::task::Poll::Pending => {
                let timeout = Duration::from_nanos(if strict { this.state.strict_read_ns.load(SeqCst) } else { this.state.read_ns.load(SeqCst) });
                if idle_timed_out(&mut this.read_sleep, timeout, cx) {
                    return std::task::Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "i/o timeout")));
                }
                std::task::Poll::Pending
            }
        }
    }
}

impl tokio::io::AsyncWrite for IdleConn {
    fn poll_write(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        let this = self.get_mut();
        match std::pin::Pin::new(&mut this.inner).poll_write(cx, buffer) {
            std::task::Poll::Ready(result) => {
                this.write_sleep = None;
                std::task::Poll::Ready(result)
            }
            std::task::Poll::Pending => {
                let timeout = Duration::from_nanos(this.state.write_ns.load(std::sync::atomic::Ordering::SeqCst));
                if idle_timed_out(&mut this.write_sleep, timeout, cx) {
                    return std::task::Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "i/o timeout")));
                }
                std::task::Poll::Pending
            }
        }
    }
    fn poll_flush(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }
    fn poll_shutdown(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}
