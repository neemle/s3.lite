//! PORT OF go-src/internal/deadlineconn/deadlineconn.go (194 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

use parking_lot::Mutex as PMutex;
use std::sync::atomic::{AtomicBool, Ordering};

// Package deadlineconn implements net.Conn wrapper with configured deadlines.

/// net.Conn - generic stream-oriented network connection (Go interface).
/// `Option<SystemTime>` == time.Time where None is the zero value.
pub trait NetConn: Send + Sync {
    fn read_into(&mut self, bytes: &mut [u8]) -> Result<usize>;
    fn write_from(&mut self, bytes: &[u8]) -> Result<usize>;
    fn close(&mut self) -> Result<()>;
    fn set_deadline(&mut self, deadline: Option<SystemTime>) -> Result<()>;
    fn set_read_deadline(&mut self, deadline: Option<SystemTime>) -> Result<()>;
    fn set_write_deadline(&mut self, deadline: Option<SystemTime>) -> Result<()>;
}

// updateInterval is the minimum time between deadline updates.
pub const UPDATE_INTERVAL: Duration = Duration::from_millis(250);

/// context.DeadlineExceeded
pub fn deadline_exceeded() -> Error {
    anyhow!("context deadline exceeded")
}

struct DeadlineConnInner {
    read_set_at: Option<SystemTime>,
    read_explicit: Option<SystemTime>, // last deadline requested by the caller.
    read_deadline_strict: bool,         // idle renewal must not extend readExplicit.
    write_set_at: Option<SystemTime>,
}

// DeadlineConn - is a generic stream-oriented network connection supporting buffered reader and read/write timeout.
pub struct DeadlineConn {
    pub conn: Box<dyn NetConn>,
    pub read_deadline: Duration,  // sets the read deadline on a connection.
    pub write_deadline: Duration, // sets the write deadline on a connection.
    pub abort_reads: AtomicBool,  // A deadline was set to indicate caller wanted the conn to time out.
    pub abort_writes: AtomicBool,
    pub inf_reads: AtomicBool,
    pub inf_writes: AtomicBool,
    mu: PMutex<DeadlineConnInner>,
}

// Unwrap will unwrap the connection and remove the deadline if applied.
// If not a *DeadlineConn, the unmodified net.Conn is returned.
// TODO(port): type assertion c.(*DeadlineConn) needs an Any downcast; takes DeadlineConn directly here.
pub fn unwrap(deadline_connection: DeadlineConn) -> Box<dyn NetConn> {
    deadline_connection.conn
}

impl DeadlineConn {
    // Sets read deadline
    pub(crate) fn arm_read_deadline(&mut self) {
        // Do not set a Read deadline, if upstream wants to cancel all reads.
        if self.read_deadline.is_zero() || self.abort_reads.load(Ordering::SeqCst) || self.inf_reads.load(Ordering::SeqCst) {
            return;
        }

        let mut state = self.mu.lock();
        if self.abort_reads.load(Ordering::SeqCst) || self.inf_reads.load(Ordering::SeqCst) {
            return;
        }

        let now = SystemTime::now();
        let since = match state.read_set_at {
            Some(deadline) => now.duration_since(deadline).unwrap_or(Duration::ZERO),
            None => Duration::MAX,
        };
        if since > UPDATE_INTERVAL {
            let mut deadline = now + self.read_deadline + UPDATE_INTERVAL;
            if state.read_deadline_strict
                && let Some(ex) = state.read_explicit
                    && ex < deadline {
                        deadline = ex;
                    }
            let _ = self.conn.set_read_deadline(Some(deadline));
            state.read_set_at = Some(now);
        }
    }

    // SetReadDeadlineStrict controls whether idle renewal may extend a deadline set
    // by SetReadDeadline or SetDeadline. The default is false. Explicit zero and
    // past deadlines retain their disable/cancel semantics in either mode.
    pub fn set_read_deadline_strict(&mut self, strict: bool) {
        let mut state = self.mu.lock();
        state.read_deadline_strict = strict;
        state.read_set_at = None;
    }

    pub(crate) fn arm_write_deadline(&mut self) {
        // Do not set a Write deadline, if upstream wants to cancel all reads.
        if self.write_deadline.is_zero() || self.abort_writes.load(Ordering::SeqCst) || self.inf_writes.load(Ordering::SeqCst) {
            return;
        }

        let mut state = self.mu.lock();
        if self.abort_writes.load(Ordering::SeqCst) {
            return;
        }
        let now = SystemTime::now();
        let since = match state.write_set_at {
            Some(deadline) => now.duration_since(deadline).unwrap_or(Duration::ZERO),
            None => Duration::MAX,
        };
        if since > UPDATE_INTERVAL {
            let _ = self.conn.set_write_deadline(Some(now + self.write_deadline + UPDATE_INTERVAL));
            state.write_set_at = Some(now);
        }
    }

    // Read - reads data from the connection using wrapped buffered reader.
    pub fn read_into(&mut self, bytes: &mut [u8]) -> Result<usize> {
        if self.abort_reads.load(Ordering::SeqCst) {
            return Err(deadline_exceeded());
        }
        self.arm_read_deadline();
        
        self.conn.read_into(bytes)
    }

    // Write - writes data to the connection.
    pub fn write_from(&mut self, bytes: &[u8]) -> Result<usize> {
        if self.abort_writes.load(Ordering::SeqCst) {
            return Err(deadline_exceeded());
        }
        self.arm_write_deadline();
        
        self.conn.write_from(bytes)
    }

    // SetDeadline will set the deadline for reads and writes.
    // A zero value for t means I/O operations will not time out.
    pub fn set_deadline(&mut self, deadline: Option<SystemTime>) -> Result<()> {
        let mut state = self.mu.lock();

        state.read_set_at = None;
        state.read_explicit = deadline;
        state.write_set_at = None;
        let past = deadline.is_some_and(|deadline| deadline < SystemTime::now());
        self.abort_reads.store(past, Ordering::SeqCst);
        self.abort_writes.store(past, Ordering::SeqCst);
        self.inf_reads.store(deadline.is_none(), Ordering::SeqCst);
        self.inf_writes.store(deadline.is_none(), Ordering::SeqCst);
        self.conn.set_deadline(deadline)
    }

    // SetReadDeadline sets the deadline for future Read calls
    // and any currently-blocked Read call.
    // A zero value for t means Read will not time out.
    pub fn set_read_deadline(&mut self, deadline: Option<SystemTime>) -> Result<()> {
        let mut state = self.mu.lock();
        let past = deadline.is_some_and(|deadline| deadline < SystemTime::now());
        self.abort_reads.store(past, Ordering::SeqCst);
        self.inf_reads.store(deadline.is_none(), Ordering::SeqCst);
        state.read_set_at = None;
        state.read_explicit = deadline;
        self.conn.set_read_deadline(deadline)
    }

    // SetWriteDeadline sets the deadline for future Write calls
    // and any currently-blocked Write call.
    // Even if write times out, it may return n > 0, indicating that
    // some of the data was successfully written.
    // A zero value for t means Write will not time out.
    pub fn set_write_deadline(&mut self, deadline: Option<SystemTime>) -> Result<()> {
        let mut state = self.mu.lock();
        let past = deadline.is_some_and(|deadline| deadline < SystemTime::now());
        self.abort_writes.store(past, Ordering::SeqCst);
        self.inf_writes.store(deadline.is_none(), Ordering::SeqCst);
        state.write_set_at = None;
        self.conn.set_write_deadline(deadline)
    }

    // Close wraps conn.Close and stops sending deadline updates.
    pub fn close(&mut self) -> Result<()> {
        self.abort_reads.store(true, Ordering::SeqCst);
        self.abort_writes.store(true, Ordering::SeqCst);
        self.conn.close()
    }

    // WithReadDeadline sets a new read side net.Conn deadline.
    pub fn with_read_deadline(mut self, timeout: Duration) -> Self {
        self.read_deadline = timeout;
        self
    }

    // WithWriteDeadline sets a new write side net.Conn deadline.
    pub fn with_write_deadline(mut self, timeout: Duration) -> Self {
        self.write_deadline = timeout;
        self
    }
}

// New - creates a new connection object wrapping net.Conn with deadlines.
pub fn new(connection: Box<dyn NetConn>) -> DeadlineConn {
    DeadlineConn {
        conn: connection,
        read_deadline: Duration::ZERO,
        write_deadline: Duration::ZERO,
        abort_reads: AtomicBool::new(false),
        abort_writes: AtomicBool::new(false),
        inf_reads: AtomicBool::new(false),
        inf_writes: AtomicBool::new(false),
        mu: PMutex::new(DeadlineConnInner {
            read_set_at: None,
            read_explicit: None,
            read_deadline_strict: false,
            write_set_at: None,
        }),
    }
}
