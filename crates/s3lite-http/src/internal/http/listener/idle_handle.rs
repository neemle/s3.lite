use crate::internal::http::dial_dnscache::Conn;
use crate::internal::http::dial_linux::set_tcp_parameters_fn;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use crate::internal::http::listener::idle_state::IdleState;

// IdleHandle - what net/http hands to ConnState callbacks as net.Conn (the *deadlineconn.DeadlineConn in Go).
#[derive(Clone)]
pub struct IdleHandle(pub(super) Arc<IdleState>);

impl IdleHandle {
// SetReadDeadlineStrict controls whether idle renewal may extend an explicit deadline: strict = one absolute
    // deadline for the next read to make progress (armed from now), otherwise every read that makes progress
    // re-arms the idle limit.
    pub fn set_read_deadline_strict(&self, strict: bool) {
        self.0.read_deadline_strict.store(strict, std::sync::atomic::Ordering::SeqCst);
        self.0.reset_read.store(true, std::sync::atomic::Ordering::SeqCst);
    }

// ClearTimeouts removes every deadline of the connection (it was taken over by another protocol).
    pub fn clear_timeouts(&self) {
        use std::sync::atomic::Ordering::SeqCst;
        self.0.strict_read_ns.store(0, SeqCst);
        self.0.read_ns.store(0, SeqCst);
        self.0.write_ns.store(0, SeqCst);
        self.0.read_deadline_strict.store(false, SeqCst);
        self.0.reset_read.store(true, SeqCst);
    }

// SetTimeouts - http.Server IdleTimeout / ReadTimeout / WriteTimeout (zero keeps the listener's setting).
    pub fn set_timeouts(&self, idle: Duration, read: Duration, write: Duration) {
        use std::sync::atomic::Ordering::SeqCst;
        if !idle.is_zero() {
            self.0.strict_read_ns.store(idle.as_nanos() as u64, SeqCst);
        }
        if !read.is_zero() {
            self.0.read_ns.store(read.as_nanos() as u64, SeqCst);
        }
        if !write.is_zero() {
            self.0.write_ns.store(write.as_nanos() as u64, SeqCst);
        }
    }
}
