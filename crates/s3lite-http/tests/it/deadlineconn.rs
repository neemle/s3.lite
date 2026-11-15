//! `deadlineconn::DeadlineConn`: a conn wrapper that renews a rolling read/write deadline on the wrapped conn and
//! honours explicit deadlines set by the caller.
use anyhow::Result;
use s3lite_http::internal::deadlineconn::{self as dc, DeadlineConn, NetConn};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

#[derive(Default)]
struct Log {
    read_deadlines: Vec<Option<SystemTime>>,
    write_deadlines: Vec<Option<SystemTime>>,
    both: Vec<Option<SystemTime>>,
    reads: usize,
    writes: Vec<Vec<u8>>,
    closed: bool,
}

struct Fake(Arc<parking_lot::Mutex<Log>>);

impl NetConn for Fake {
    fn Read(&mut self, b: &mut [u8]) -> Result<usize> {
        self.0.lock().reads += 1;
        b[0] = 42;
        Ok(1)
    }
    fn Write(&mut self, b: &[u8]) -> Result<usize> {
        self.0.lock().writes.push(b.to_vec());
        Ok(b.len())
    }
    fn Close(&mut self) -> Result<()> {
        self.0.lock().closed = true;
        Ok(())
    }
    fn SetDeadline(&mut self, t: Option<SystemTime>) -> Result<()> {
        self.0.lock().both.push(t);
        Ok(())
    }
    fn SetReadDeadline(&mut self, t: Option<SystemTime>) -> Result<()> {
        self.0.lock().read_deadlines.push(t);
        Ok(())
    }
    fn SetWriteDeadline(&mut self, t: Option<SystemTime>) -> Result<()> {
        self.0.lock().write_deadlines.push(t);
        Ok(())
    }
}

fn conn() -> (DeadlineConn, Arc<parking_lot::Mutex<Log>>) {
    let log = Arc::new(parking_lot::Mutex::new(Log::default()));
    (dc::New(Box::new(Fake(log.clone()))), log)
}

#[test]
fn without_configured_deadlines_the_wrapped_conn_is_never_touched() {
    let (mut c, log) = conn();
    let mut b = [0u8; 4];
    assert_eq!(c.Read(&mut b).unwrap(), 1);
    assert_eq!(c.Write(b"hi").unwrap(), 2);
    let l = log.lock();
    assert!(l.read_deadlines.is_empty() && l.write_deadlines.is_empty());
    assert_eq!(l.writes, vec![b"hi".to_vec()]);
}

#[test]
fn a_read_sets_a_deadline_of_now_plus_the_configured_time_and_the_update_interval() {
    let (c, log) = conn();
    let mut c = c.WithReadDeadline(Duration::from_secs(10));
    let before = SystemTime::now();
    c.Read(&mut [0u8; 1]).unwrap();
    let d = log.lock().read_deadlines[0].expect("a deadline");
    assert!(d >= before + Duration::from_secs(10) + dc::updateInterval);
    assert!(d <= SystemTime::now() + Duration::from_secs(10) + dc::updateInterval);
}

#[test]
fn deadline_updates_are_rate_limited_to_one_per_interval() {
    let (c, log) = conn();
    let mut c = c.WithReadDeadline(Duration::from_secs(10)).WithWriteDeadline(Duration::from_secs(10));
    for _ in 0..50 {
        c.Read(&mut [0u8; 1]).unwrap();
        c.Write(b"x").unwrap();
    }
    let l = log.lock();
    assert_eq!(l.read_deadlines.len(), 1);
    assert_eq!(l.write_deadlines.len(), 1);
    assert_eq!(l.reads, 50);
}

#[test]
fn strict_mode_clamps_the_rolling_deadline_to_the_explicit_one() {
    let (c, log) = conn();
    let mut c = c.WithReadDeadline(Duration::from_secs(60));
    let explicit = SystemTime::now() + Duration::from_secs(5);
    c.SetReadDeadline(Some(explicit)).unwrap();
    c.SetReadDeadlineStrict(true);
    c.Read(&mut [0u8; 1]).unwrap();
    let l = log.lock();
    assert_eq!(l.read_deadlines.len(), 2, "the explicit set and one renewal");
    assert_eq!(l.read_deadlines[1], Some(explicit), "idle renewal must not extend an explicit deadline");
}

#[test]
fn non_strict_mode_lets_the_rolling_deadline_extend_past_the_explicit_one() {
    let (c, log) = conn();
    let mut c = c.WithReadDeadline(Duration::from_secs(60));
    let explicit = SystemTime::now() + Duration::from_secs(5);
    c.SetReadDeadline(Some(explicit)).unwrap();
    c.Read(&mut [0u8; 1]).unwrap();
    let l = log.lock();
    assert!(l.read_deadlines.last().copied().flatten().unwrap() > explicit + Duration::from_secs(30));
}

#[test]
fn a_past_deadline_aborts_reads_and_writes_without_calling_the_conn() {
    let (mut c, log) = conn();
    c.SetDeadline(Some(SystemTime::now() - Duration::from_secs(1))).unwrap();
    let e = c.Read(&mut [0u8; 1]).unwrap_err();
    assert_eq!(e.to_string(), dc::DeadlineExceeded().to_string());
    assert!(c.Write(b"x").is_err());
    let l = log.lock();
    assert_eq!(l.reads, 0);
    assert!(l.writes.is_empty());
    assert_eq!(l.both.len(), 1, "the explicit deadline is forwarded");
}

#[test]
fn a_read_deadline_in_the_past_leaves_writes_alone() {
    let (mut c, _log) = conn();
    c.SetReadDeadline(Some(SystemTime::now() - Duration::from_secs(1))).unwrap();
    assert!(c.Read(&mut [0u8; 1]).is_err());
    assert_eq!(c.Write(b"ok").unwrap(), 2);
}

#[test]
fn a_write_deadline_in_the_past_leaves_reads_alone() {
    let (mut c, _log) = conn();
    c.SetWriteDeadline(Some(SystemTime::now() - Duration::from_secs(1))).unwrap();
    assert!(c.Write(b"no").is_err());
    assert_eq!(c.Read(&mut [0u8; 1]).unwrap(), 1);
}

#[test]
fn clearing_the_deadline_stops_the_rolling_renewal() {
    let (c, log) = conn();
    let mut c = c.WithReadDeadline(Duration::from_secs(10));
    c.SetReadDeadline(None).unwrap();
    c.Read(&mut [0u8; 1]).unwrap();
    let l = log.lock();
    assert_eq!(l.read_deadlines, vec![None], "only the explicit clear reached the conn");
}

#[test]
fn close_closes_the_conn_and_aborts_later_io() {
    let (mut c, log) = conn();
    c.Close().unwrap();
    assert!(log.lock().closed);
    assert!(c.Read(&mut [0u8; 1]).is_err());
    assert!(c.Write(b"x").is_err());
}

#[test]
fn unwrap_hands_back_the_inner_conn() {
    let (c, log) = conn();
    let mut inner = dc::Unwrap(c);
    inner.Write(b"direct").unwrap();
    assert_eq!(log.lock().writes, vec![b"direct".to_vec()]);
}

#[test]
fn deadline_exceeded_has_the_context_text() {
    assert_eq!(dc::DeadlineExceeded().to_string(), "context deadline exceeded");
}
