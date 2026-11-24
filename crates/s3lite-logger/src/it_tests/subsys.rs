//! `Subsys*` entry points: the subsystem is a parameter, the entries are those of the plain `LogIf` family.
use crate::it_tests::common::{ctx, env, system, MemSink};
use anyhow::anyhow;
use crate::internal::logger::{self as logger, Subsys, subsys_log_always_if, subsys_log_if, subsys_log_once_if};

#[test]
fn log_if_names_the_api_after_the_subsystem() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    subsys_log_if(&ctx(), Subsys::STORAGE, anyhow!("disk failed"), &[]);
    let logs = sink.logs.lock();
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].api.as_ref().unwrap().name, "SYSTEM.storage");
}

#[test]
fn log_if_ignores_no_error_and_ignored_errors_but_log_always_if_does_not() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    subsys_log_if(&ctx(), Subsys::STORAGE, None::<&anyhow::Error>, &[]);
    subsys_log_if(&ctx(), Subsys::STORAGE, anyhow!("context canceled"), &[]);
    assert!(sink.logs.lock().is_empty());
    subsys_log_always_if(&ctx(), Subsys::STORAGE, anyhow!("context canceled"), &[]);
    subsys_log_always_if(&ctx(), Subsys::STORAGE, None::<&anyhow::Error>, &[]);
    assert_eq!(sink.logs.lock().len(), 1);
}

#[test]
fn log_once_if_logs_one_entry_per_id_and_error() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    for _ in 0..3 {
        subsys_log_once_if(&ctx(), Subsys::BOOTSTRAP, anyhow!("peer down"), "boot-1", &[]);
    }
    assert_eq!(sink.logs.lock().len(), 1);
    assert_eq!(logger::LOG_ONCE.id_map.lock()["boot-1"], "peer down");
    assert_eq!(sink.logs.lock()[0].api.as_ref().unwrap().name, "SYSTEM.bootstrap");
}
