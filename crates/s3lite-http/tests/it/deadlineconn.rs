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
    fn read_into(&mut self, bytes: &mut [u8]) -> Result<usize> {
        self.0.lock().reads += 1;
        bytes[0] = 42;
        Ok(1)
    }
    fn write_from(&mut self, bytes: &[u8]) -> Result<usize> {
        self.0.lock().writes.push(bytes.to_vec());
        Ok(bytes.len())
    }
    fn close(&mut self) -> Result<()> {
        self.0.lock().closed = true;
        Ok(())
    }
    fn set_deadline(&mut self, system_time: Option<SystemTime>) -> Result<()> {
        self.0.lock().both.push(system_time);
        Ok(())
    }
    fn set_read_deadline(&mut self, system_time: Option<SystemTime>) -> Result<()> {
        self.0.lock().read_deadlines.push(system_time);
        Ok(())
    }
    fn set_write_deadline(&mut self, system_time: Option<SystemTime>) -> Result<()> {
        self.0.lock().write_deadlines.push(system_time);
        Ok(())
    }
}

fn conn() -> (DeadlineConn, Arc<parking_lot::Mutex<Log>>) {
    let log = Arc::new(parking_lot::Mutex::new(Log::default()));
    (dc::new(Box::new(Fake(log.clone()))), log)
}

#[test]
fn without_configured_deadlines_the_wrapped_conn_is_never_touched() {
    let (mut deadline_conn, log) = conn();
    let mut buf = [0u8; 4];
    assert_eq!(deadline_conn.read_into(&mut buf).unwrap(), 1);
    assert_eq!(deadline_conn.write_from(b"hi").unwrap(), 2);
    let test_log = log.lock();
    assert!(test_log.read_deadlines.is_empty() && test_log.write_deadlines.is_empty());
    assert_eq!(test_log.writes, vec![b"hi".to_vec()]);
}

#[test]
fn a_read_sets_a_deadline_of_now_plus_the_configured_time_and_the_update_interval() {
    let (deadline_conn, log) = conn();
    let mut deadline_conn = deadline_conn.with_read_deadline(Duration::from_secs(10));
    let before = SystemTime::now();
    deadline_conn.read_into(&mut [0u8; 1]).unwrap();
    let deadline = log.lock().read_deadlines[0].expect("a deadline");
    assert!(deadline >= before + Duration::from_secs(10) + dc::UPDATE_INTERVAL);
    assert!(deadline <= SystemTime::now() + Duration::from_secs(10) + dc::UPDATE_INTERVAL);
}

#[test]
fn deadline_updates_are_rate_limited_to_one_per_interval() {
    let (deadline_conn, log) = conn();
    let mut deadline_conn = deadline_conn.with_read_deadline(Duration::from_secs(10)).with_write_deadline(Duration::from_secs(10));
    for _ in 0..50 {
        deadline_conn.read_into(&mut [0u8; 1]).unwrap();
        deadline_conn.write_from(b"x").unwrap();
    }
    let test_log = log.lock();
    assert_eq!(test_log.read_deadlines.len(), 1);
    assert_eq!(test_log.write_deadlines.len(), 1);
    assert_eq!(test_log.reads, 50);
}

#[test]
fn strict_mode_clamps_the_rolling_deadline_to_the_explicit_one() {
    let (deadline_conn, log) = conn();
    let mut deadline_conn = deadline_conn.with_read_deadline(Duration::from_secs(60));
    let explicit = SystemTime::now() + Duration::from_secs(5);
    deadline_conn.set_read_deadline(Some(explicit)).unwrap();
    deadline_conn.set_read_deadline_strict(true);
    deadline_conn.read_into(&mut [0u8; 1]).unwrap();
    let test_log = log.lock();
    assert_eq!(test_log.read_deadlines.len(), 2, "the explicit set and one renewal");
    assert_eq!(test_log.read_deadlines[1], Some(explicit), "idle renewal must not extend an explicit deadline");
}

#[test]
fn non_strict_mode_lets_the_rolling_deadline_extend_past_the_explicit_one() {
    let (deadline_conn, log) = conn();
    let mut deadline_conn = deadline_conn.with_read_deadline(Duration::from_secs(60));
    let explicit = SystemTime::now() + Duration::from_secs(5);
    deadline_conn.set_read_deadline(Some(explicit)).unwrap();
    deadline_conn.read_into(&mut [0u8; 1]).unwrap();
    let test_log = log.lock();
    assert!(test_log.read_deadlines.last().copied().flatten().unwrap() > explicit + Duration::from_secs(30));
}

#[test]
fn a_past_deadline_aborts_reads_and_writes_without_calling_the_conn() {
    let (mut deadline_conn, log) = conn();
    deadline_conn.set_deadline(Some(SystemTime::now() - Duration::from_secs(1))).unwrap();
    let error = deadline_conn.read_into(&mut [0u8; 1]).unwrap_err();
    assert_eq!(error.to_string(), dc::deadline_exceeded().to_string());
    assert!(deadline_conn.write_from(b"x").is_err());
    let test_log = log.lock();
    assert_eq!(test_log.reads, 0);
    assert!(test_log.writes.is_empty());
    assert_eq!(test_log.both.len(), 1, "the explicit deadline is forwarded");
}

#[test]
fn a_read_deadline_in_the_past_leaves_writes_alone() {
    let (mut deadline_conn, _log) = conn();
    deadline_conn.set_read_deadline(Some(SystemTime::now() - Duration::from_secs(1))).unwrap();
    assert!(deadline_conn.read_into(&mut [0u8; 1]).is_err());
    assert_eq!(deadline_conn.write_from(b"ok").unwrap(), 2);
}

#[test]
fn a_write_deadline_in_the_past_leaves_reads_alone() {
    let (mut deadline_conn, _log) = conn();
    deadline_conn.set_write_deadline(Some(SystemTime::now() - Duration::from_secs(1))).unwrap();
    assert!(deadline_conn.write_from(b"no").is_err());
    assert_eq!(deadline_conn.read_into(&mut [0u8; 1]).unwrap(), 1);
}

#[test]
fn clearing_the_deadline_stops_the_rolling_renewal() {
    let (deadline_conn, log) = conn();
    let mut deadline_conn = deadline_conn.with_read_deadline(Duration::from_secs(10));
    deadline_conn.set_read_deadline(None).unwrap();
    deadline_conn.read_into(&mut [0u8; 1]).unwrap();
    let test_log = log.lock();
    assert_eq!(test_log.read_deadlines, vec![None], "only the explicit clear reached the conn");
}

#[test]
fn close_closes_the_conn_and_aborts_later_io() {
    let (mut deadline_conn, log) = conn();
    deadline_conn.close().unwrap();
    assert!(log.lock().closed);
    assert!(deadline_conn.read_into(&mut [0u8; 1]).is_err());
    assert!(deadline_conn.write_from(b"x").is_err());
}

#[test]
fn unwrap_hands_back_the_inner_conn() {
    let (deadline_conn, log) = conn();
    let mut inner = dc::unwrap(deadline_conn);
    inner.write_from(b"direct").unwrap();
    assert_eq!(log.lock().writes, vec![b"direct".to_vec()]);
}

#[test]
fn deadline_exceeded_has_the_context_text() {
    assert_eq!(dc::deadline_exceeded().to_string(), "context deadline exceeded");
}
