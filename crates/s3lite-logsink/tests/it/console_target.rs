//! The console sink: plain, JSON and event output, entries without a trace, and writer failures.
use crate::common::clean;
use parking_lot::Mutex;
use s3lite_gostd::vendor::time::GoTime;
use s3lite_kernel::domain::kernel::gotime;
use s3lite_logsink::internal::logger::target::console;
use s3lite_logsink::internal::logger::{self as logger};
use s3lite_madmin::logger::log;
use s3lite_testkit::catch_panic;
use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Clone, Default)]
struct Buf(Arc<Mutex<Vec<u8>>>);

impl Buf {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock()).to_string()
    }
}

impl Write for Buf {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn target() -> (Box<console::Target>, Buf) {
    let buf = Buf::default();
    (console::New(Box::new(buf.clone())), buf)
}

fn error_entry() -> log::Entry {
    log::Entry {
        Level: logger::ErrorKind.to_string(),
        DeploymentID: "dep-1".into(),
        RequestID: "req-1".into(),
        RemoteHost: "10.0.0.2".into(),
        Host: "node1".into(),
        UserAgent: "mc/1".into(),
        Time: gotime::Now(),
        API: Some(log::API {
            Name: "PutObject".into(),
            Args: Some(log::Args { Bucket: "b".into(), Object: "o".into(), VersionID: "v1".into(), ..Default::default() }),
        }),
        Trace: Some(log::Trace {
            Message: "disk failed".into(),
            Source: vec!["a.rs:1:f()".into(), "b.rs:2:g()".into()],
            Variables: HashMap::from([("pool".to_string(), serde_json::json!("1"))]),
        }),
        ..Default::default()
    }
}

#[test]
fn identity_of_the_sink() {
    let (t, _) = target();
    assert_eq!((t.String().as_str(), t.Endpoint().as_str()), ("console", ""));
    t.Validate().unwrap();
}

#[test]
fn an_error_entry_prints_api_request_fields_message_tags_and_numbered_trace() {
    let _e = clean();
    let (t, buf) = target();
    t.Send(&error_entry()).unwrap();
    let out = buf.text();
    assert!(out.contains("API: PutObject(bucket=b, object=o, versionId=v1)"), "{out}");
    assert!(out.contains("\nDeploymentID: dep-1\nRequestID: req-1\nRemoteHost: 10.0.0.2\nHost: node1\nUserAgent: mc/1\n"), "{out}");
    assert!(out.contains("Error: ") && out.contains("disk failed"), "{out}");
    assert!(out.contains("pool=\"1\""), "{out}");
    assert!(out.contains("       2: a.rs:1:f()") && out.contains("       1: b.rs:2:g()"), "the oldest frame carries the highest number: {out}");
}

#[test]
fn an_entry_without_api_is_internal() {
    let _e = clean();
    let (t, buf) = target();
    let mut e = error_entry();
    e.API = None;
    t.Send(&e).unwrap();
    assert!(buf.text().contains("\nINTERNAL\n"), "{}", buf.text());
}

/// Entries have no trace when no stack frame could be resolved (stripped binaries). They used to be rejected, which
/// silently lost every error log on the console.
#[test]
fn an_entry_without_a_trace_is_printed_instead_of_rejected() {
    let _e = clean();
    let (t, buf) = target();
    let mut e = error_entry();
    e.Trace = None;
    e.Message = "plain failure".into();
    t.Send(&e).unwrap();
    assert!(buf.text().contains("plain failure"), "{}", buf.text());
}

#[test]
fn an_event_entry_is_just_the_message() {
    let _e = clean();
    let (t, buf) = target();
    let e = log::Entry { Level: logger::EventKind.to_string(), Message: "healed 3 objects".into(), ..Default::default() };
    t.Send(&e).unwrap();
    assert_eq!(buf.text(), "healed 3 objects\n");
}

#[test]
fn json_mode_prints_the_entry_as_one_json_line() {
    let _e = clean();
    logger::EnableJSON();
    let (t, buf) = target();
    t.Send(&error_entry()).unwrap();
    logger::jsonFlag.store(false, Ordering::SeqCst);
    logger::quietFlag.store(false, Ordering::SeqCst);
    let text = buf.text();
    assert_eq!(text.lines().count(), 1);
    let v: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
    assert_eq!((v["level"].as_str(), v["deploymentid"].as_str()), (Some("ERROR"), Some("dep-1")));
    assert_eq!(v["api"]["args"]["bucket"], "b");
}

#[test]
fn anything_but_a_log_entry_is_rejected() {
    let (t, buf) = target();
    let err = t.Send(&"not an entry").unwrap_err();
    assert!(err.to_string().contains("Uexpected log entry structure"), "{err}");
    assert_eq!(buf.text(), "");
}

struct FailingWriter(Arc<AtomicBool>);

impl Write for FailingWriter {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if self.0.load(Ordering::SeqCst) {
            panic!("tty vanished");
        }
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A writer that panics while the target holds its lock must not poison the target for later entries.
#[test]
fn a_panicking_writer_does_not_poison_the_console_target() {
    let _e = clean();
    let armed = Arc::new(AtomicBool::new(true));
    let t = console::New(Box::new(FailingWriter(armed.clone())));
    let e = log::Entry { Level: logger::EventKind.to_string(), Message: "x".into(), ..Default::default() };
    assert_eq!(catch_panic(|| t.Send(&e)).unwrap_err(), "tty vanished");
    armed.store(false, Ordering::SeqCst);
    t.Send(&e).unwrap();
    let _ = gotime::Now().IsZero();
}
