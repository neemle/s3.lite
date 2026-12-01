use super::{format_api, new};
use crate::admin_types::logger::log;
use crate::internal::logger::{EVENT_KIND, JSON_FLAG};
use crate::pkg::env;
use parking_lot::Mutex;
use serde_json::json;
use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::Ordering;

struct ConsoleMode(bool);

#[test]
fn console_api_label_omits_parentheses_when_request_arguments_are_empty() {
    let api = log::API { name: "ListBuckets".into(), args: Some(log::Args::default()) };

    assert_eq!(format_api(Some(&api)), "API: ListBuckets");
}

impl ConsoleMode {
    fn set(json: bool) -> Self {
        Self(JSON_FLAG.swap(json, Ordering::SeqCst))
    }
}

impl Drop for ConsoleMode {
    fn drop(&mut self) {
        JSON_FLAG.store(self.0, Ordering::SeqCst);
    }
}

#[derive(Clone, Default)]
struct Output(Arc<Mutex<Vec<u8>>>);

impl Output {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().clone()).unwrap()
    }
}

impl Write for Output {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.lock().write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn console_writes_an_event_as_one_message_line() {
    let _guard = env::lock_set_env();
    let _mode = ConsoleMode::set(false);
    let output = Output::default();
    let target = new(Box::new(output.clone()));
    let event = log::Entry {
        level: EVENT_KIND.into(),
        message: "ready to accept requests".into(),
        ..Default::default()
    };

    target.deliver_entry(&event).unwrap();

    assert_eq!(output.text(), "ready to accept requests\n");
    assert_eq!(target.string(), "console");
    assert!(target.endpoint().is_empty());
    assert!(target.ensure_valid().is_ok());
}

#[test]
fn console_writes_request_details_and_trace_for_an_api_error() {
    let _guard = env::lock_set_env();
    let _mode = ConsoleMode::set(false);
    let output = Output::default();
    let target = new(Box::new(output.clone()));
    let entry = log::Entry {
        deployment_id: "deployment-a".into(),
        request_id: "request-0123".into(),
        remote_host: "10.0.0.10:35000".into(),
        host: "storage.example".into(),
        user_agent: "test-client/1".into(),
        api: Some(log::API {
            name: "GetObject".into(),
            args: Some(log::Args {
                bucket: "archive".into(),
                object: "daily.log".into(),
                version_id: "v123".into(),
                ..Default::default()
            }),
        }),
        trace: Some(log::Trace {
            message: "read from disk failed".into(),
            source: vec!["object.rs:42".into(), "disk.rs:14".into()],
            variables: [
                ("drive".into(), json!("disk-2")),
                ("attempt".into(), json!(2)),
                ("optional".into(), json!("")),
            ]
            .into(),
        }),
        ..Default::default()
    };

    target.deliver_entry(&entry).unwrap();

    let text = output.text();
    for expected in [
        "API: GetObject(bucket=archive, object=daily.log, versionId=v123)",
        "DeploymentID: deployment-a",
        "RequestID: request-0123",
        "RemoteHost: 10.0.0.10:35000",
        "Host: storage.example",
        "UserAgent: test-client/1",
        "read from disk failed",
        "drive=\"disk-2\"",
        "attempt=2",
        "2: object.rs:42",
        "1: disk.rs:14",
    ] {
        assert!(text.contains(expected), "{expected} missing from {text}");
    }
    assert!(!text.contains("optional="));
}

#[test]
fn console_prints_errors_without_stack_frames_and_includes_multi_object_counts() {
    let _guard = env::lock_set_env();
    let _mode = ConsoleMode::set(false);
    let output = Output::default();
    let target = new(Box::new(output.clone()));
    let internal = log::Entry {
        message: "log source unavailable".into(),
        ..Default::default()
    };
    let deletion = log::Entry {
        api: Some(log::API {
            name: "DeleteObjects".into(),
            args: Some(log::Args {
                bucket: "archive".into(),
                objects: vec![log::ObjectVersion {
                    object_name: "old.log".into(),
                    ..Default::default()
                }],
                ..Default::default()
            }),
        }),
        message: "delete failed".into(),
        ..Default::default()
    };

    target.deliver_entry(&internal).unwrap();
    target.deliver_entry(&deletion).unwrap();

    let text = output.text();
    assert!(text.contains("INTERNAL"));
    assert!(text.contains("log source unavailable"));
    assert!(text.contains("API: DeleteObjects(bucket=archive, multiObject=true, numberOfObjects=1)"));
    assert!(text.contains("delete failed"));
    assert!(!text.contains("DeploymentID:"));
}

#[test]
fn console_json_outputs_a_round_trippable_entry_and_rejects_other_input_types() {
    let _guard = env::lock_set_env();
    let _mode = ConsoleMode::set(true);
    let output = Output::default();
    let target = new(Box::new(output.clone()));
    let entry = log::Entry {
        level: EVENT_KIND.into(),
        message: "ready\nfor requests".into(),
        ..Default::default()
    };

    let error = target.deliver_entry(&"invalid entry").unwrap_err();
    assert!(error.to_string().contains("log entry structure"));
    target.deliver_entry(&entry).unwrap();
    let recorded = output.text();

    assert_eq!(recorded.lines().count(), 1);
    assert_eq!(serde_json::from_str::<log::Entry>(&recorded).unwrap(), entry);
}

struct BrokenOutput;

impl Write for BrokenOutput {
    fn write(&mut self, _data: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(io::ErrorKind::BrokenPipe, "console disconnected"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn console_reports_writer_errors_in_text_and_json_modes() {
    let _guard = env::lock_set_env();
    let target = new(Box::new(BrokenOutput));
    let event = log::Entry {
        level: EVENT_KIND.into(),
        message: "ready".into(),
        ..Default::default()
    };
    let error_entry = log::Entry {
        message: "request failed".into(),
        ..Default::default()
    };

    for (json, entry) in [(false, &event), (false, &error_entry), (true, &event)] {
        let _mode = ConsoleMode::set(json);
        let error = target.deliver_entry(entry).unwrap_err();
        assert_eq!(
            error.downcast_ref::<io::Error>().unwrap().kind(),
            io::ErrorKind::BrokenPipe
        );
    }
}
