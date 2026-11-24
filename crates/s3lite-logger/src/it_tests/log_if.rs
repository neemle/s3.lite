//! The `LogIf` family: which entries reach the system targets and what is in them.
use crate::it_tests::common::{ctx, env, system, MemSink, Mode};
use anyhow::anyhow;
use crate::internal::logger::{self as logger, new_req_info, RequestOrigin, set_req_info};
use s3lite_testkit::catch_panic;
use std::sync::atomic::Ordering;

#[test]
fn an_error_becomes_one_entry_with_the_request_fields() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    let request = new_req_info(&RequestOrigin { remote_host: "10.0.0.7", user_agent: "mc/1.0", deployment_id: "dep-1", request_id: "req-1", api: "GetObject", ..Default::default() }, "photos", "a/b.jpg");
    let test_set_req_info = set_req_info(&ctx(), request);
    logger::log_if(&test_set_req_info, "api", anyhow!("disk failed"), &[]);
    let logs = sink.logs.lock();
    assert_eq!(logs.len(), 1);
    let log = &logs[0];
    assert_eq!(log.level, logger::ERROR_KIND);
    assert_eq!((log.remote_host.as_str(), log.user_agent.as_str()), ("10.0.0.7", "mc/1.0"));
    assert_eq!((log.deployment_id.as_str(), log.request_id.as_str()), ("dep-1", "req-1"));
    let api = log.api.as_ref().unwrap();
    assert_eq!(api.name, "GetObject", "an explicit API name wins over the subsystem");
    let args = api.args.as_ref().unwrap();
    assert_eq!((args.bucket.as_str(), args.object.as_str()), ("photos", "a/b.jpg"));
    drop(logs);
    assert!(sink.messages()[0].contains("disk failed"), "{:?}", sink.messages());
}

#[test]
fn without_request_info_the_subsystem_names_the_api() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    logger::log_if(&ctx(), "replication", anyhow!("boom"), &[]);
    let logs = sink.logs.lock();
    assert_eq!(logs[0].api.as_ref().unwrap().name, "SYSTEM.replication");
}

#[test]
fn tags_of_the_request_travel_in_the_trace_variables() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    let request = new_req_info(&RequestOrigin { api: "PutObject", ..Default::default() }, "b", "o");
    request.append_tags("pool", "2");
    let test_set_req_info = set_req_info(&ctx(), request);
    logger::log_if(&test_set_req_info, "api", anyhow!("boom"), &[]);
    let logs = sink.logs.lock();
    // a trace is only attached when stack frames are available; the tags never leak into the plain message
    match &logs[0].trace {
        Some(trace) => assert_eq!(trace.variables.get("pool"), Some(&serde_json::Value::String("2".into()))),
        None => assert!(!logs[0].message.contains("pool")),
    }
}

#[test]
fn nothing_is_sent_for_no_error_for_ignored_errors_or_when_disabled() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    logger::log_if(&ctx(), "s", None::<&anyhow::Error>, &[]);
    logger::log_if(&ctx(), "s", anyhow!("context canceled"), &[]);
    logger::log_if(&ctx(), "s", anyhow!("http: Server closed"), &[]);
    logger::log_if(&ctx(), "s", anyhow!("drive not found"), &[]);
    assert!(sink.logs.lock().is_empty());
    logger::DISABLE_LOG.store(true, Ordering::SeqCst);
    logger::log_if(&ctx(), "s", anyhow!("real"), &[]);
    logger::log_always_if(&ctx(), "s", anyhow!("real"), &[]);
    logger::event(&ctx(), "s", "hello", &[]);
    assert!(sink.logs.lock().is_empty(), "DisableLog silences every kind");
}

#[test]
fn log_always_if_logs_errors_that_log_if_ignores() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    logger::log_always_if(&ctx(), "s", anyhow!("context canceled"), &[]);
    logger::log_always_if(&ctx(), "s", None::<&anyhow::Error>, &[]);
    assert_eq!(sink.logs.lock().len(), 1);
}

#[test]
fn the_error_kind_sets_the_level() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    logger::log_if(&ctx(), "s", anyhow!("w"), &[logger::WARNING_KIND]);
    logger::log_if(&ctx(), "s", anyhow!("f"), &[logger::FATAL_KIND]);
    let levels: Vec<String> = sink.logs.lock().iter().map(|entry| entry.level.clone()).collect();
    assert_eq!(levels, vec![logger::WARNING_KIND.to_string(), logger::FATAL_KIND.to_string()]);
}

#[test]
fn event_formats_the_message_and_uses_the_event_level() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    logger::event(&ctx(), "heal", "healed %s in %d ms", &[&"bucket1", &42]);
    let logs = sink.logs.lock();
    assert_eq!(logs[0].level, logger::EVENT_KIND);
    assert_eq!(logs[0].message, "healed bucket1 in 42 ms");
}

#[test]
fn the_deployment_id_comes_from_the_hook_unless_the_request_has_one() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    logger::set_http_hooks(logger::HttpHooks { deployment_id: std::sync::Arc::new(|| String::from("from-hook")), server_version: std::sync::Arc::new(String::new) });
    logger::log_if(&ctx(), "s", anyhow!("a"), &[]);
    let test_set_req_info = set_req_info(&ctx(), new_req_info(&RequestOrigin { deployment_id: "own", api: "X", ..Default::default() }, "", ""));
    logger::log_if(&test_set_req_info, "s", anyhow!("b"), &[]);
    let ids: Vec<String> = sink.logs.lock().iter().map(|entry| entry.deployment_id.clone()).collect();
    assert_eq!(ids, vec!["from-hook", "own"]);
}

#[test]
fn anonymous_mode_hashes_the_names_and_drops_the_tag_values() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    logger::enable_anonymous();
    let request = new_req_info(&RequestOrigin { remote_host: "10.1.1.1", api: "GetObject", ..Default::default() }, "secret-bucket", "secret/key");
    request.append_tags("k", "v");
    logger::log_if(&set_req_info(&ctx(), request), "s", anyhow!("boom"), &[]);
    let logs = sink.logs.lock();
    let log = &logs[0];
    let args = log.api.as_ref().unwrap().args.as_ref().unwrap();
    assert_eq!(args.bucket, logger::hash_string("secret-bucket"));
    assert_eq!(args.object, logger::hash_string("secret/key"));
    assert_eq!(log.remote_host, logger::hash_string("10.1.1.1"));
    assert!(!args.bucket.contains("secret"));
    assert!(log.trace.as_ref().map(|trace| trace.variables.is_empty()).unwrap_or(true));
}

#[test]
fn hash_string_is_a_stable_256_bit_hex_digest() {
    let test_hash_string = logger::hash_string("abc");
    assert_eq!(test_hash_string.len(), 64);
    assert!(test_hash_string.chars().all(|hex_char| hex_char.is_ascii_hexdigit()));
    assert_eq!(test_hash_string, logger::hash_string("abc"));
    assert_ne!(test_hash_string, logger::hash_string("abd"));
    assert_ne!(logger::hash_string(""), test_hash_string);
}

#[test]
fn a_failing_target_is_reported_on_the_console_target() {
    let _e = env();
    let bad = MemSink::http("bad");
    bad.set_mode(Mode::Fail);
    let good = MemSink::http("good");
    let console = MemSink::console();
    system(&[&bad, &good]);
    *logger::CONSOLE_TGT.write() = Some(console.clone());
    logger::log_if(&ctx(), "s", anyhow!("boom"), &[]);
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
    logger::log_if(&ctx(), "s", anyhow!("boom"), &[]);
    assert!(bad.logs.lock().is_empty());
}

#[test]
fn log_if_not_skips_the_listed_error_targets() {
    #[derive(Debug, PartialEq, thiserror::Error)]
    #[error("gone")]
    struct Gone;
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    logger::log_if_not(&ctx(), "s", Some(&anyhow!("other")), &[&Gone]);
    logger::log_if_not(&ctx(), "s", None, &[&Gone]);
    logger::log_if_not(&ctx(), "s", Some(&anyhow::Error::new(Gone)), &[&Gone]);
    logger::log_if_not(&ctx(), "s", Some(&anyhow!("context canceled")), &[&Gone]);
    assert_eq!(sink.logs.lock().len(), 1, "only the error that is neither ignored nor listed is logged");
}

#[test]
fn critical_if_logs_and_then_panics_with_err_critical() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    logger::critical_if(&ctx(), None::<&anyhow::Error>, &[]);
    assert!(sink.logs.lock().is_empty());
    let test_catch_unwind = std::panic::catch_unwind(|| logger::critical_if(&ctx(), anyhow!("fatal disk"), &[]));
    let payload = test_catch_unwind.unwrap_err();
    assert!(payload.downcast_ref::<logger::ErrCriticalT>().is_some(), "the payload is ErrCritical");
    assert_eq!(sink.logs.lock().len(), 1);
    assert_eq!(catch_panic(|| logger::critical_if(&ctx(), anyhow!("x"), &[])), Err("non-string panic payload".to_string()));
}

#[test]
fn every_shape_of_optional_error_is_accepted_and_only_a_present_error_is_logged() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    let error = anyhow!("shape");
    logger::log_if(&ctx(), "s", &error, &[]);
    logger::log_if(&ctx(), "s", Some(&error), &[]);
    logger::log_if(&ctx(), "s", Some(anyhow!("owned option")), &[]);
    logger::log_if(&ctx(), "s", None::<anyhow::Error>, &[]);
    logger::log_if(&ctx(), "s", Err::<(), _>(anyhow!("result error")), &[]);
    logger::log_if(&ctx(), "s", Ok::<(), anyhow::Error>(()), &[]);
    assert_eq!(sink.logs.lock().len(), 4);
}

#[test]
fn the_objects_of_the_request_are_part_of_the_entry_arguments() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    let request = logger::ReqInfo {
        objects: vec![logger::ObjectVersion { object_name: "a".into(), version_id: "v1".into() }],
        ..new_req_info(&RequestOrigin { api: "DeleteMultipleObjects", ..Default::default() }, "photos", "")
    };
    logger::log_if(&set_req_info(&ctx(), request), "api", anyhow!("failed"), &[]);
    let logs = sink.logs.lock();
    let args = logs[0].api.as_ref().unwrap().args.as_ref().unwrap();
    assert_eq!(args.objects.iter().map(|item| (item.object_name.as_str(), item.version_id.as_str())).collect::<Vec<_>>(), [("a", "v1")]);
}

#[test]
fn disabled_logging_silences_the_console_target_too() {
    let _e = env();
    let console = MemSink::console();
    *logger::CONSOLE_TGT.write() = Some(console.clone());
    logger::DISABLE_LOG.store(true, Ordering::SeqCst);
    logger::log_once_console_if(&ctx(), "s", anyhow!("quiet"), "id", &[]);
    assert!(console.logs.lock().is_empty());
}

#[test]
fn the_default_error_format_is_the_intro_and_the_error() {
    assert_eq!(logger::default_error_format("starting", &anyhow!("no disk"), true), "msg: starting\n err:no disk");
}
