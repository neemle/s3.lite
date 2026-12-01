use super::target::loggertypes::{TARGET_CONSOLE, TARGET_HTTP, TARGET_KAFKA, TargetStats, TargetType};
use super::*;
use crate::admin_types::logger::{audit as audit_types, log};
use anyhow::{Result, anyhow};
use parking_lot::{Mutex, MutexGuard};
use std::any::Any;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

struct RecordingSink {
    name: &'static str,
    kind: TargetType,
    initializing_fails: AtomicBool,
    delivery_fails: bool,
    initializations: AtomicUsize,
    cancelled: Option<std::sync::mpsc::Sender<&'static str>>,
    logs: Mutex<Vec<log::Entry>>,
    audits: Mutex<Vec<audit_types::Entry>>,
}

impl RecordingSink {
    fn new(name: &'static str, kind: TargetType) -> Self {
        Self {
            name,
            kind,
            initializing_fails: AtomicBool::new(false),
            delivery_fails: false,
            initializations: AtomicUsize::new(0),
            cancelled: None,
            logs: Mutex::new(Vec::new()),
            audits: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait::async_trait]
impl Target for RecordingSink {
    fn string(&self) -> String {
        self.name.to_owned()
    }

    fn endpoint(&self) -> String {
        self.name.to_owned()
    }

    fn stats(&self) -> TargetStats {
        TargetStats {
            total_messages: (self.logs.lock().len() + self.audits.lock().len()) as i64,
            ..Default::default()
        }
    }

    async fn initialize(&self, _ctx: &Ctx) -> Result<()> {
        self.initializations.fetch_add(1, Ordering::Relaxed);
        if self.initializing_fails.load(Ordering::Relaxed) {
            return Err(anyhow!("receiver could not initialize"));
        }
        Ok(())
    }

    fn is_online(&self, _ctx: &Ctx) -> bool {
        !self.initializing_fails.load(Ordering::Relaxed)
    }

    fn cancel(&self) {
        if let Some(cancelled) = &self.cancelled {
            cancelled.send(self.name).unwrap();
        }
    }

    fn deliver_entry(&self, _ctx: &Ctx, entry: &dyn Any) -> Result<()> {
        if self.delivery_fails {
            return Err(anyhow!("receiver unavailable"));
        }
        if let Some(entry) = entry.downcast_ref::<log::Entry>() {
            self.logs.lock().push(entry.clone());
        } else {
            self.audits
                .lock()
                .push(entry.downcast_ref::<audit_types::Entry>().unwrap().clone());
        }
        Ok(())
    }

    fn type_(&self) -> TargetType {
        self.kind
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

struct TestTargets {
    _serial: MutexGuard<'static, ()>,
    system_targets: Vec<Arc<dyn Target>>,
    audit_targets: Vec<Arc<dyn Target>>,
    console: Option<Arc<dyn Target>>,
    old_log_once: HashMap<String, String>,
    flags: [bool; 2],
}

impl TestTargets {
    fn empty() -> Self {
        let serial = TEST_LOGGER_GLOBALS.lock();
        let system_targets = std::mem::take(&mut *SYSTEM_TARGETS.mu.write());
        let audit_targets = std::mem::take(&mut *AUDIT_TARGETS.mu.write());
        let console = CONSOLE_TGT.write().take();
        let old_log_once = std::mem::take(&mut *LOG_ONCE.id_map.lock());
        let flags = [&DISABLE_LOG, &ANON_FLAG].map(|flag| flag.swap(false, Ordering::SeqCst));
        Self {
            _serial: serial,
            system_targets,
            audit_targets,
            console,
            old_log_once,
            flags,
        }
    }
}

impl Drop for TestTargets {
    fn drop(&mut self) {
        SYSTEM_TARGETS.set(std::mem::take(&mut self.system_targets));
        AUDIT_TARGETS.set(std::mem::take(&mut self.audit_targets));
        *CONSOLE_TGT.write() = self.console.take();
        *LOG_ONCE.id_map.lock() = std::mem::take(&mut self.old_log_once);
        for (flag, value) in [&DISABLE_LOG, &ANON_FLAG].into_iter().zip(self.flags) {
            flag.store(value, Ordering::SeqCst);
        }
    }
}

#[tokio::test]
async fn registration_initializes_a_sink_once_and_keeps_the_first_console() {
    let _targets = TestTargets::empty();
    let context = Ctx::background();
    let first = Arc::new(RecordingSink::new("first-console", TARGET_CONSOLE));
    let second = Arc::new(RecordingSink::new("second-console", TARGET_CONSOLE));
    add_system_target(&context, first.clone()).await.unwrap();
    add_system_target(&context, first.clone()).await.unwrap();
    add_system_target(&context, second).await.unwrap();
    let kafka = Arc::new(RecordingSink::new("kafka", TARGET_KAFKA));
    add_system_target(&context, kafka).await.unwrap();

    assert_eq!(first.initializations.load(Ordering::Relaxed), 1);
    assert_eq!(CONSOLE_TGT.read().as_ref().unwrap().string(), "first-console");
    let (consoles, other) = split_targets(&system_targets(), TARGET_CONSOLE);
    assert_eq!(consoles.len(), 2);
    assert_eq!(other[0].string(), "kafka");
    assert_eq!(current_stats().len(), 3);
}

#[tokio::test]
async fn registration_can_retry_after_a_sink_initialization_failure() {
    let _targets = TestTargets::empty();
    let context = Ctx::background();
    let sink = Arc::new(RecordingSink::new("failed-sink", TARGET_HTTP));
    sink.initializing_fails.store(true, Ordering::Relaxed);

    let error = add_system_target(&context, sink.clone()).await.unwrap_err();
    assert!(system_targets().is_empty());
    assert_eq!(error.to_string(), "receiver could not initialize");
    sink.initializing_fails.store(false, Ordering::Relaxed);
    add_system_target(&context, sink.clone()).await.unwrap();
    assert_eq!(system_targets()[0].string(), "failed-sink");
    assert_eq!(sink.initializations.load(Ordering::Relaxed), 2);
}

#[test]
fn system_log_calls_filter_expected_errors_and_keep_the_event_kind() {
    let _targets = TestTargets::empty();
    let context = Ctx::background();
    let journal = Arc::new(RecordingSink::new("journal", TARGET_HTTP));
    SYSTEM_TARGETS.set(vec![journal.clone()]);
    let cancelled = anyhow!("context canceled");
    log_always_if(&context, "storage", None::<&crate::prelude::Error>, &[]);
    log_if(&context, "storage", None::<&crate::prelude::Error>, &[]);
    subsys_log_if(&context, Subsys::STORAGE, &cancelled, &[]);
    log_if_not(
        &context,
        "storage",
        Some(&anyhow!("resource busy")),
        &[&s3lite_errkit::ErrText("resource busy")],
    );
    subsys_log_always_if(&context, Subsys::STORAGE, &cancelled, &[]);
    event(&context, "scheduler", "scheduled %s", &[&"backup"]);
    DISABLE_LOG.store(true, Ordering::SeqCst);
    log_if(&context, "storage", anyhow!("hidden"), &[]);
    event(&context, "scheduler", "hidden", &[]);

    let records = journal.logs.lock();
    let [error, event] = records.as_slice() else {
        panic!("expected one error and one event")
    };
    assert_eq!(error.api.as_ref().unwrap().name, "SYSTEM.storage");
    assert!(message_of(error).contains("context canceled"));
    assert_eq!(event.level, EVENT_KIND);
    assert_eq!(event.message, "scheduled backup");
}

#[test]
fn sink_failures_are_reported_to_the_console_and_other_sinks_still_receive_the_event() {
    let _targets = TestTargets::empty();
    let context = Ctx::background();
    let mut failed = RecordingSink::new("failed", TARGET_HTTP);
    failed.delivery_fails = true;
    let healthy = Arc::new(RecordingSink::new("healthy", TARGET_HTTP));
    let console = Arc::new(RecordingSink::new("console", TARGET_CONSOLE));
    SYSTEM_TARGETS.set(vec![Arc::new(failed), healthy.clone()]);
    event(&context, "", "background check before the console is registered", &[]);
    *CONSOLE_TGT.write() = Some(console.clone());

    event(&context, "", "background check", &[]);

    let records = console.logs.lock();
    let [fallback] = records.as_slice() else {
        panic!("expected the console fallback")
    };
    assert!(message_of(fallback).contains("failed"));
    assert_eq!(fallback.level, EVENT_KIND);
    assert_eq!(healthy.logs.lock()[0].api.as_ref().unwrap().name, "SYSTEM");
    assert_eq!(current_stats()["sys_http_1"].total_messages, 2);
}

#[test]
fn direct_registry_insertion_preserves_identity_and_cancel_reaches_every_sink() {
    let registry = new_targets_list();
    let (cancelled, notifications) = std::sync::mpsc::channel();
    let first: Arc<dyn Target> = Arc::new(RecordingSink {
        cancelled: Some(cancelled.clone()),
        ..RecordingSink::new("first", TARGET_HTTP)
    });
    let second: Arc<dyn Target> = Arc::new(RecordingSink {
        cancelled: Some(cancelled),
        ..RecordingSink::new("second", TARGET_HTTP)
    });
    assert!(registry.add_if_absent(first.clone()));
    assert!(!registry.add_if_absent(first));
    assert!(registry.add_if_absent(second));

    cancel_targets(&registry.get());

    let mut stopped = [
        notifications.recv_timeout(Duration::from_secs(5)).unwrap(),
        notifications.recv_timeout(Duration::from_secs(5)).unwrap(),
    ];
    stopped.sort_unstable();
    assert_eq!(stopped, ["first", "second"]);
    assert_eq!(TargetType(99).string(), "TargetType(99)");
}

#[test]
fn console_and_subsystem_log_once_filter_and_deduplicate_independently() {
    let _targets = TestTargets::empty();
    let context = Ctx::background();
    let journal = Arc::new(RecordingSink::new("journal", TARGET_HTTP));
    let console = Arc::new(RecordingSink::new("console", TARGET_CONSOLE));
    SYSTEM_TARGETS.set(vec![journal.clone()]);
    let error = anyhow!("endpoint unavailable");
    log_once_console_if(&context, "storage", &error, "before-console", &[]);
    *CONSOLE_TGT.write() = Some(console.clone());

    log_once_if(&context, "storage", None::<&crate::prelude::Error>, "none", &[]);
    log_once_console_if(&context, "storage", None::<&crate::prelude::Error>, "none", &[]);
    for _ in 0..2 {
        subsys_log_once_if(&context, Subsys::ETCD, &error, "etcd", &[]);
        log_once_console_if(&context, "storage", &error, "console-only", &[]);
    }
    DISABLE_LOG.store(true, Ordering::SeqCst);
    log_once_console_if(&context, "storage", &error, "disabled", &[]);

    let system_logs = journal.logs.lock();
    assert_eq!(system_logs.len(), 1);
    assert_eq!(system_logs[0].api.as_ref().unwrap().name, "SYSTEM.etcd");
    let console_logs = console.logs.lock();
    assert_eq!(console_logs.len(), 1);
    assert_eq!(console_logs[0].api.as_ref().unwrap().name, "SYSTEM.storage");
}

#[test]
fn critical_errors_are_logged_before_the_critical_panic() {
    let _targets = TestTargets::empty();
    let context = Ctx::background();
    let journal = Arc::new(RecordingSink::new("journal", TARGET_HTTP));
    SYSTEM_TARGETS.set(vec![journal.clone()]);
    critical_if(&context, None::<&crate::prelude::Error>, &[]);
    log_if_not(&context, "storage", None, &[]);
    let ignored = &s3lite_errkit::ErrText("resource busy");
    log_if_not(&context, "storage", Some(&anyhow!("disk unavailable")), &[ignored]);

    let critical = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        critical_if(&context, anyhow!("error reading metadata"), &[]);
    })).unwrap_err();

    assert!(critical.is::<ErrCriticalT>());
    let logs = journal.logs.lock();
    assert_eq!(logs.len(), 2);
    assert!(message_of(&logs[0]).contains("disk unavailable"));
    assert!(message_of(&logs[1]).contains("error reading metadata"));
}

#[test]
fn anonymous_errors_hide_request_names_tags_and_message_details() {
    let _targets = TestTargets::empty();
    let journal = Arc::new(RecordingSink::new("journal", TARGET_HTTP));
    SYSTEM_TARGETS.set(vec![journal.clone()]);
    let request = new_req_info(
        &RequestOrigin {
            api: "GetObject",
            remote_host: "192.0.2.10",
            deployment_id: "archive-site",
            ..Default::default()
        },
        "archive",
        "reports/daily",
    );
    request.append_tags("node", "internal-host");
    let context = set_req_info(&Ctx::background(), request);
    enable_anonymous();

    log_if(&context, "", anyhow!("a sensitive error"), &[]);

    let records = journal.logs.lock();
    let [record] = records.as_slice() else {
        panic!("expected one anonymized error")
    };
    let args = record.api.as_ref().unwrap().args.as_ref().unwrap();
    assert_eq!(record.deployment_id, "archive-site");
    assert_eq!(record.remote_host, hash_string("192.0.2.10"));
    assert_eq!(args.bucket, hash_string("archive"));
    assert_eq!(args.object, hash_string("reports/daily"));
    assert!(record.trace.as_ref().is_none_or(|trace| trace.variables.is_empty()));
    assert!(!message_of(record).contains("a sensitive error"));
    assert!(!serde_json::to_string(record).unwrap().contains("internal-host"));
}

#[test]
fn audit_delivery_reports_a_repeated_sink_failure_once() {
    let _targets = TestTargets::empty();
    let context = Ctx::background();
    audit_log_with(&context, None, (HashMap::new(), &[]), None);
    let journal = Arc::new(RecordingSink::new("journal", TARGET_HTTP));
    let audit_sink = Arc::new(RecordingSink::new("archive", TARGET_HTTP));
    let mut failed = RecordingSink::new("offline-audit", TARGET_HTTP);
    failed.delivery_fails = true;
    SYSTEM_TARGETS.set(vec![journal.clone()]);
    AUDIT_TARGETS.set(vec![audit_sink.clone(), Arc::new(failed)]);
    let entry = Arc::new(audit_types::Entry {
        trigger: "periodic task".into(),
        ..Default::default()
    });
    let context = set_audit_entry(&context, entry);

    audit_log_with(&context, None, (HashMap::new(), &[]), None);
    audit_log_with(&context, None, (HashMap::new(), &[]), None);

    assert_eq!(audit_sink.audits.lock().len(), 2);
    assert_eq!(audit_sink.audits.lock()[0].trigger, "periodic task");
    let logs = journal.logs.lock();
    let [error] = logs.as_slice() else {
        panic!("expected one audit error")
    };
    assert!(message_of(error).contains("offline-audit"));
    drop(logs);
    assert_eq!(current_stats()["audit_http_1"].total_messages, 2);
}

#[test]
fn an_incoming_request_is_delivered_as_an_audit_record() {
    let _targets = TestTargets::empty();
    let audit_sink = Arc::new(RecordingSink::new("archive", TARGET_HTTP));
    AUDIT_TARGETS.set(vec![audit_sink.clone()]);
    let context = Ctx::background();
    let headers = http::HeaderMap::new();
    let mut response_headers = http::HeaderMap::new();
    response_headers.insert("x-amz-request-id", "head-42".parse().unwrap());
    let audit_call = AuditCall {
        host: "bucket.example",
        path: "/bucket/key",
        raw_query: "",
        remote_host: "192.0.2.20",
        content_length: 0,
        request_headers: &headers,
        response_headers: &response_headers,
    };

    audit_log_with(&context, Some(&audit_call), (HashMap::new(), &[]), None);

    let audits = audit_sink.audits.lock();
    assert_eq!(audits.len(), 1);
    assert_eq!(audits[0].trigger, "incoming");
    assert_eq!(audits[0].request_id, "head-42");
    assert!(!audits[0].resp_header.contains_key("ETag"));
    assert_eq!(audits[0].api.output_bytes, -1);
}

fn message_of(entry: &log::Entry) -> &str {
    entry.trace.as_ref().map_or(&entry.message, |trace| &trace.message)
}
