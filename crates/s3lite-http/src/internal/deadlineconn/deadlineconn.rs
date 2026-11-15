//! PORT OF go-src/internal/deadlineconn/deadlineconn.go (194 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use parking_lot::Mutex as PMutex;
use std::sync::atomic::{AtomicBool, Ordering};

// Package deadlineconn implements net.Conn wrapper with configured deadlines.

/// net.Conn - generic stream-oriented network connection (Go interface).
/// `Option<SystemTime>` == time.Time where None is the zero value.
pub trait NetConn: Send + Sync {
    fn Read(&mut self, b: &mut [u8]) -> Result<usize>;
    fn Write(&mut self, b: &[u8]) -> Result<usize>;
    fn Close(&mut self) -> Result<()>;
    fn SetDeadline(&mut self, t: Option<SystemTime>) -> Result<()>;
    fn SetReadDeadline(&mut self, t: Option<SystemTime>) -> Result<()>;
    fn SetWriteDeadline(&mut self, t: Option<SystemTime>) -> Result<()>;
}

// updateInterval is the minimum time between deadline updates.
pub const updateInterval: Duration = Duration::from_millis(250);

/// context.DeadlineExceeded
pub fn DeadlineExceeded() -> Error {
    anyhow!("context deadline exceeded")
}

struct DeadlineConnInner {
    readSetAt: Option<SystemTime>,
    readExplicit: Option<SystemTime>, // last deadline requested by the caller.
    readDeadlineStrict: bool,         // idle renewal must not extend readExplicit.
    writeSetAt: Option<SystemTime>,
}

// DeadlineConn - is a generic stream-oriented network connection supporting buffered reader and read/write timeout.
pub struct DeadlineConn {
    pub Conn: Box<dyn NetConn>,
    pub readDeadline: Duration,  // sets the read deadline on a connection.
    pub writeDeadline: Duration, // sets the write deadline on a connection.
    pub abortReads: AtomicBool,  // A deadline was set to indicate caller wanted the conn to time out.
    pub abortWrites: AtomicBool,
    pub infReads: AtomicBool,
    pub infWrites: AtomicBool,
    mu: PMutex<DeadlineConnInner>,
}

// Unwrap will unwrap the connection and remove the deadline if applied.
// If not a *DeadlineConn, the unmodified net.Conn is returned.
// TODO(port): type assertion c.(*DeadlineConn) needs an Any downcast; takes DeadlineConn directly here.
pub fn Unwrap(c: DeadlineConn) -> Box<dyn NetConn> {
    c.Conn
}

impl DeadlineConn {
    // Sets read deadline
    pub fn setReadDeadline(&mut self) {
        // Do not set a Read deadline, if upstream wants to cancel all reads.
        if self.readDeadline.is_zero() || self.abortReads.load(Ordering::SeqCst) || self.infReads.load(Ordering::SeqCst) {
            return;
        }

        let mut g = self.mu.lock();
        if self.abortReads.load(Ordering::SeqCst) || self.infReads.load(Ordering::SeqCst) {
            return;
        }

        let now = SystemTime::now();
        let since = match g.readSetAt {
            Some(t) => now.duration_since(t).unwrap_or(Duration::ZERO),
            None => Duration::MAX,
        };
        if since > updateInterval {
            let mut deadline = now + self.readDeadline + updateInterval;
            if g.readDeadlineStrict {
                if let Some(ex) = g.readExplicit {
                    if ex < deadline {
                        deadline = ex;
                    }
                }
            }
            let _ = self.Conn.SetReadDeadline(Some(deadline));
            g.readSetAt = Some(now);
        }
    }

    // SetReadDeadlineStrict controls whether idle renewal may extend a deadline set
    // by SetReadDeadline or SetDeadline. The default is false. Explicit zero and
    // past deadlines retain their disable/cancel semantics in either mode.
    pub fn SetReadDeadlineStrict(&mut self, strict: bool) {
        let mut g = self.mu.lock();
        g.readDeadlineStrict = strict;
        g.readSetAt = None;
    }

    pub fn setWriteDeadline(&mut self) {
        // Do not set a Write deadline, if upstream wants to cancel all reads.
        if self.writeDeadline.is_zero() || self.abortWrites.load(Ordering::SeqCst) || self.infWrites.load(Ordering::SeqCst) {
            return;
        }

        let mut g = self.mu.lock();
        if self.abortWrites.load(Ordering::SeqCst) {
            return;
        }
        let now = SystemTime::now();
        let since = match g.writeSetAt {
            Some(t) => now.duration_since(t).unwrap_or(Duration::ZERO),
            None => Duration::MAX,
        };
        if since > updateInterval {
            let _ = self.Conn.SetWriteDeadline(Some(now + self.writeDeadline + updateInterval));
            g.writeSetAt = Some(now);
        }
    }

    // Read - reads data from the connection using wrapped buffered reader.
    pub fn Read(&mut self, b: &mut [u8]) -> Result<usize> {
        if self.abortReads.load(Ordering::SeqCst) {
            return Err(DeadlineExceeded());
        }
        self.setReadDeadline();
        let n = self.Conn.Read(b);
        n
    }

    // Write - writes data to the connection.
    pub fn Write(&mut self, b: &[u8]) -> Result<usize> {
        if self.abortWrites.load(Ordering::SeqCst) {
            return Err(DeadlineExceeded());
        }
        self.setWriteDeadline();
        let n = self.Conn.Write(b);
        n
    }

    // SetDeadline will set the deadline for reads and writes.
    // A zero value for t means I/O operations will not time out.
    pub fn SetDeadline(&mut self, t: Option<SystemTime>) -> Result<()> {
        let mut g = self.mu.lock();

        g.readSetAt = None;
        g.readExplicit = t;
        g.writeSetAt = None;
        let past = t.map_or(false, |t| t < SystemTime::now());
        self.abortReads.store(past, Ordering::SeqCst);
        self.abortWrites.store(past, Ordering::SeqCst);
        self.infReads.store(t.is_none(), Ordering::SeqCst);
        self.infWrites.store(t.is_none(), Ordering::SeqCst);
        self.Conn.SetDeadline(t)
    }

    // SetReadDeadline sets the deadline for future Read calls
    // and any currently-blocked Read call.
    // A zero value for t means Read will not time out.
    pub fn SetReadDeadline(&mut self, t: Option<SystemTime>) -> Result<()> {
        let mut g = self.mu.lock();
        let past = t.map_or(false, |t| t < SystemTime::now());
        self.abortReads.store(past, Ordering::SeqCst);
        self.infReads.store(t.is_none(), Ordering::SeqCst);
        g.readSetAt = None;
        g.readExplicit = t;
        self.Conn.SetReadDeadline(t)
    }

    // SetWriteDeadline sets the deadline for future Write calls
    // and any currently-blocked Write call.
    // Even if write times out, it may return n > 0, indicating that
    // some of the data was successfully written.
    // A zero value for t means Write will not time out.
    pub fn SetWriteDeadline(&mut self, t: Option<SystemTime>) -> Result<()> {
        let mut g = self.mu.lock();
        let past = t.map_or(false, |t| t < SystemTime::now());
        self.abortWrites.store(past, Ordering::SeqCst);
        self.infWrites.store(t.is_none(), Ordering::SeqCst);
        g.writeSetAt = None;
        self.Conn.SetWriteDeadline(t)
    }

    // Close wraps conn.Close and stops sending deadline updates.
    pub fn Close(&mut self) -> Result<()> {
        self.abortReads.store(true, Ordering::SeqCst);
        self.abortWrites.store(true, Ordering::SeqCst);
        self.Conn.Close()
    }

    // WithReadDeadline sets a new read side net.Conn deadline.
    pub fn WithReadDeadline(mut self, d: Duration) -> Self {
        self.readDeadline = d;
        self
    }

    // WithWriteDeadline sets a new write side net.Conn deadline.
    pub fn WithWriteDeadline(mut self, d: Duration) -> Self {
        self.writeDeadline = d;
        self
    }
}

// New - creates a new connection object wrapping net.Conn with deadlines.
pub fn New(c: Box<dyn NetConn>) -> DeadlineConn {
    DeadlineConn {
        Conn: c,
        readDeadline: Duration::ZERO,
        writeDeadline: Duration::ZERO,
        abortReads: AtomicBool::new(false),
        abortWrites: AtomicBool::new(false),
        infReads: AtomicBool::new(false),
        infWrites: AtomicBool::new(false),
        mu: PMutex::new(DeadlineConnInner {
            readSetAt: None,
            readExplicit: None,
            readDeadlineStrict: false,
            writeSetAt: None,
        }),
    }
}
