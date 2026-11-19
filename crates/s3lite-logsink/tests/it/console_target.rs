//! The console sink: plain, JSON and event output, entries without a trace, and writer failures.
use s3lite_time::Timestamp;
use crate::common::clean;
use parking_lot::Mutex;
use s3lite_logsink::internal::logger::target::console;
use s3lite_logsink::internal::logger::{self as logger};
use s3lite_admin_types::logger::log;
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
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn target() -> (Box<console::Target>, Buf) {
    let buffer = Buf::default();
    (console::new(Box::new(buffer.clone())), buffer)
}

fn error_entry() -> log::Entry {
    log::Entry {
        level: logger::ERROR_KIND.to_string(),
        deployment_id: "dep-1".into(),
        request_id: "req-1".into(),
        remote_host: "10.0.0.2".into(),
        host: "node1".into(),
        user_agent: "mc/1".into(),
        time: Timestamp::now(),
        api: Some(log::API {
            name: "PutObject".into(),
            args: Some(log::Args { bucket: "b".into(), object: "o".into(), version_id: "v1".into(), ..Default::default() }),
        }),
        trace: Some(log::Trace {
            message: "disk failed".into(),
            source: vec!["a.rs:1:f()".into(), "b.rs:2:g()".into()],
            variables: HashMap::from([("pool".to_string(), serde_json::json!("1"))]),
        }),
        ..Default::default()
    }
}

#[test]
fn identity_of_the_sink() {
    let (test_target, _) = target();
    assert_eq!((test_target.string().as_str(), test_target.endpoint().as_str()), ("console", ""));
    test_target.ensure_valid().unwrap();
}

#[test]
fn an_error_entry_prints_api_request_fields_message_tags_and_numbered_trace() {
    let _e = clean();
    let (test_target, buffer) = target();
    test_target.deliver_entry(&error_entry()).unwrap();
    let out = buffer.text();
    assert!(out.contains("API: PutObject(bucket=b, object=o, versionId=v1)"), "{out}");
    assert!(out.contains("\nDeploymentID: dep-1\nRequestID: req-1\nRemoteHost: 10.0.0.2\nHost: node1\nUserAgent: mc/1\n"), "{out}");
    assert!(out.contains("Error: ") && out.contains("disk failed"), "{out}");
    assert!(out.contains("pool=\"1\""), "{out}");
    assert!(out.contains("       2: a.rs:1:f()") && out.contains("       1: b.rs:2:g()"), "the oldest frame carries the highest number: {out}");
}

#[test]
fn an_entry_without_api_is_internal() {
    let _e = clean();
    let (test_target, buffer) = target();
    let mut entry = error_entry();
    entry.api = None;
    test_target.deliver_entry(&entry).unwrap();
    assert!(buffer.text().contains("\nINTERNAL\n"), "{}", buffer.text());
}

/// Entries have no trace when no stack frame could be resolved (stripped binaries). They used to be rejected, which
/// silently lost every error log on the console.
#[test]
fn an_entry_without_a_trace_is_printed_instead_of_rejected() {
    let _e = clean();
    let (test_target, buffer) = target();
    let mut entry = error_entry();
    entry.trace = None;
    entry.message = "plain failure".into();
    test_target.deliver_entry(&entry).unwrap();
    assert!(buffer.text().contains("plain failure"), "{}", buffer.text());
}

#[test]
fn an_event_entry_is_just_the_message() {
    let _e = clean();
    let (test_target, buffer) = target();
    let entry = log::Entry { level: logger::EVENT_KIND.to_string(), message: "healed 3 objects".into(), ..Default::default() };
    test_target.deliver_entry(&entry).unwrap();
    assert_eq!(buffer.text(), "healed 3 objects\n");
}

#[test]
fn json_mode_prints_the_entry_as_one_json_line() {
    let _e = clean();
    logger::enable_json();
    let (test_target, buffer) = target();
    test_target.deliver_entry(&error_entry()).unwrap();
    logger::JSON_FLAG.store(false, Ordering::SeqCst);
    logger::QUIET_FLAG.store(false, Ordering::SeqCst);
    let text = buffer.text();
    assert_eq!(text.lines().count(), 1);
    let parsed: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
    assert_eq!((parsed["level"].as_str(), parsed["deploymentid"].as_str()), (Some("ERROR"), Some("dep-1")));
    assert_eq!(parsed["api"]["args"]["bucket"], "b");
}

#[test]
fn anything_but_a_log_entry_is_rejected() {
    let (test_target, buffer) = target();
    let error = test_target.deliver_entry(&"not an entry").unwrap_err();
    assert!(error.to_string().contains("Uexpected log entry structure"), "{error}");
    assert_eq!(buffer.text(), "");
}

struct FailingWriter(Arc<AtomicBool>);

impl Write for FailingWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.0.load(Ordering::SeqCst) {
            panic!("tty vanished");
        }
        Ok(bytes.len())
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
    let mem_sink = console::new(Box::new(FailingWriter(armed.clone())));
    let entry = log::Entry { level: logger::EVENT_KIND.to_string(), message: "x".into(), ..Default::default() };
    assert_eq!(catch_panic(|| mem_sink.deliver_entry(&entry)).unwrap_err(), "tty vanished");
    armed.store(false, Ordering::SeqCst);
    mem_sink.deliver_entry(&entry).unwrap();
    let _ = Timestamp::now().is_zero();
}
