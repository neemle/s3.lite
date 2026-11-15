//! The `LogIf` family: which entries reach the system targets and what is in them.
use crate::common::{ctx, env, system, MemSink, Mode};
use anyhow::anyhow;
use s3lite_logger::internal::logger::{self as logger, NewReqInfo, SetReqInfo};
use s3lite_testkit::catch_panic;
use std::sync::atomic::Ordering;

#[test]
fn an_error_becomes_one_entry_with_the_request_fields() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    let req = NewReqInfo("10.0.0.7", "mc/1.0", "dep-1", "req-1", "GetObject", "photos", "a/b.jpg");
    let c = SetReqInfo(&ctx(), req);
    logger::LogIf(&c, "api", anyhow!("disk failed"), &[]);
    let logs = sink.logs.lock();
    assert_eq!(logs.len(), 1);
    let e = &logs[0];
    assert_eq!(e.Level, logger::ErrorKind);
    assert_eq!((e.RemoteHost.as_str(), e.UserAgent.as_str()), ("10.0.0.7", "mc/1.0"));
    assert_eq!((e.DeploymentID.as_str(), e.RequestID.as_str()), ("dep-1", "req-1"));
    let api = e.API.as_ref().unwrap();
    assert_eq!(api.Name, "GetObject", "an explicit API name wins over the subsystem");
    let args = api.Args.as_ref().unwrap();
    assert_eq!((args.Bucket.as_str(), args.Object.as_str()), ("photos", "a/b.jpg"));
    drop(logs);
    assert!(sink.messages()[0].contains("disk failed"), "{:?}", sink.messages());
}

#[test]
fn without_request_info_the_subsystem_names_the_api() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    logger::LogIf(&ctx(), "replication", anyhow!("boom"), &[]);
    let logs = sink.logs.lock();
    assert_eq!(logs[0].API.as_ref().unwrap().Name, "SYSTEM.replication");
}

#[test]
fn tags_of_the_request_travel_in_the_trace_variables() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    let req = NewReqInfo("", "", "", "", "PutObject", "b", "o");
    req.AppendTags("pool", "2");
    let c = SetReqInfo(&ctx(), req);
    logger::LogIf(&c, "api", anyhow!("boom"), &[]);
    let logs = sink.logs.lock();
    // a trace is only attached when stack frames are available; the tags never leak into the plain message
    match &logs[0].Trace {
        Some(t) => assert_eq!(t.Variables.get("pool"), Some(&serde_json::Value::String("2".into()))),
        None => assert!(!logs[0].Message.contains("pool")),
    }
}

#[test]
fn nothing_is_sent_for_no_error_for_ignored_errors_or_when_disabled() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    logger::LogIf(&ctx(), "s", None::<&anyhow::Error>, &[]);
    logger::LogIf(&ctx(), "s", anyhow!("context canceled"), &[]);
    logger::LogIf(&ctx(), "s", anyhow!("http: Server closed"), &[]);
    logger::LogIf(&ctx(), "s", anyhow!("drive not found"), &[]);
    assert!(sink.logs.lock().is_empty());
    logger::DisableLog.store(true, Ordering::SeqCst);
    logger::LogIf(&ctx(), "s", anyhow!("real"), &[]);
    logger::LogAlwaysIf(&ctx(), "s", anyhow!("real"), &[]);
    logger::Event(&ctx(), "s", "hello", &[]);
    assert!(sink.logs.lock().is_empty(), "DisableLog silences every kind");
}

#[test]
fn log_always_if_logs_errors_that_log_if_ignores() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    logger::LogAlwaysIf(&ctx(), "s", anyhow!("context canceled"), &[]);
    logger::LogAlwaysIf(&ctx(), "s", None::<&anyhow::Error>, &[]);
    assert_eq!(sink.logs.lock().len(), 1);
}

#[test]
fn the_error_kind_sets_the_level() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    logger::LogIf(&ctx(), "s", anyhow!("w"), &[logger::WarningKind]);
    logger::LogIf(&ctx(), "s", anyhow!("f"), &[logger::FatalKind]);
    let levels: Vec<String> = sink.logs.lock().iter().map(|e| e.Level.clone()).collect();
    assert_eq!(levels, vec![logger::WarningKind.to_string(), logger::FatalKind.to_string()]);
}

#[test]
fn event_formats_the_message_and_uses_the_event_level() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    logger::Event(&ctx(), "heal", "healed %s in %d ms", &[&"bucket1", &42]);
    let logs = sink.logs.lock();
    assert_eq!(logs[0].Level, logger::EventKind);
    assert_eq!(logs[0].Message, "healed bucket1 in 42 ms");
}

#[test]
fn the_deployment_id_comes_from_the_hook_unless_the_request_has_one() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    logger::SetHttpHooks(logger::HttpHooks { DeploymentID: || "from-hook".into(), ServerVersion: String::new, SourceIP: |_| String::new(), Response: |_| None });
    logger::LogIf(&ctx(), "s", anyhow!("a"), &[]);
    let c = SetReqInfo(&ctx(), NewReqInfo("", "", "own", "", "X", "", ""));
    logger::LogIf(&c, "s", anyhow!("b"), &[]);
    let ids: Vec<String> = sink.logs.lock().iter().map(|e| e.DeploymentID.clone()).collect();
    assert_eq!(ids, vec!["from-hook", "own"]);
}

#[test]
fn anonymous_mode_hashes_the_names_and_drops_the_tag_values() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    logger::EnableAnonymous();
    let req = NewReqInfo("10.1.1.1", "", "", "", "GetObject", "secret-bucket", "secret/key");
    req.AppendTags("k", "v");
    logger::LogIf(&SetReqInfo(&ctx(), req), "s", anyhow!("boom"), &[]);
    let logs = sink.logs.lock();
    let e = &logs[0];
    let args = e.API.as_ref().unwrap().Args.as_ref().unwrap();
    assert_eq!(args.Bucket, logger::HashString("secret-bucket"));
    assert_eq!(args.Object, logger::HashString("secret/key"));
    assert_eq!(e.RemoteHost, logger::HashString("10.1.1.1"));
    assert!(!args.Bucket.contains("secret"));
    assert!(e.Trace.as_ref().map(|t| t.Variables.is_empty()).unwrap_or(true));
}

#[test]
fn hash_string_is_a_stable_256_bit_hex_digest() {
    let a = logger::HashString("abc");
    assert_eq!(a.len(), 64);
    assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(a, logger::HashString("abc"));
    assert_ne!(a, logger::HashString("abd"));
    assert_ne!(logger::HashString(""), a);
}

#[test]
fn a_failing_target_is_reported_on_the_console_target() {
    let _e = env();
    let bad = MemSink::http("bad");
    bad.set_mode(Mode::Fail);
    let good = MemSink::http("good");
    let console = MemSink::console();
    system(&[&bad, &good]);
    *logger::consoleTgt.write() = Some(console.clone());
    logger::LogIf(&ctx(), "s", anyhow!("boom"), &[]);
    assert_eq!(good.logs.lock().len(), 1, "the healthy target still gets the entry");
    let msgs = console.messages();
    assert_eq!(msgs.len(), 1);
    assert!(msgs[0].contains("unable to send log event to Logger target (bad)"), "{msgs:?}");
    assert!(msgs[0].contains("sink bad is down"));
}

#[test]
fn a_failing_target_without_a_console_target_is_dropped_silently() {
    let _e = env();
    let bad = MemSink::http("bad");
    bad.set_mode(Mode::Fail);
    system(&[&bad]);
    logger::LogIf(&ctx(), "s", anyhow!("boom"), &[]);
    assert!(bad.logs.lock().is_empty());
}

#[test]
fn log_if_not_skips_the_listed_error_targets() {
    use s3lite_gostd::vendor::errors::SentinelErr;
    static GONE: SentinelErr = SentinelErr::new("gone");
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    logger::LogIfNot(&ctx(), "s", Some(&anyhow!("other")), &[&GONE]);
    logger::LogIfNot(&ctx(), "s", None, &[&GONE]);
    assert_eq!(sink.logs.lock().len(), 1);
}

#[test]
fn critical_if_logs_and_then_panics_with_err_critical() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    logger::CriticalIf(&ctx(), None::<&anyhow::Error>, &[]);
    assert!(sink.logs.lock().is_empty());
    let r = std::panic::catch_unwind(|| logger::CriticalIf(&ctx(), anyhow!("fatal disk"), &[]));
    let payload = r.unwrap_err();
    assert!(payload.downcast_ref::<logger::ErrCriticalT>().is_some(), "the payload is ErrCritical");
    assert_eq!(sink.logs.lock().len(), 1);
    assert_eq!(catch_panic(|| logger::CriticalIf(&ctx(), anyhow!("x"), &[])), Err("non-string panic payload".to_string()));
}
