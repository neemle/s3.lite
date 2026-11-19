//! The target registry: registration, statistics, grouping and cancellation.
use crate::common::{ctx, env, MemSink};
use s3lite_logger::internal::logger::target::loggertypes::{TARGET_CONSOLE, TARGET_HTTP, TARGET_KAFKA, TargetType};
use s3lite_logger::internal::logger::{self as logger, LogSink};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn dynarc(mem_sink: &Arc<MemSink>) -> Arc<dyn LogSink> {
    mem_sink.clone()
}

#[tokio::test]
async fn add_system_target_initializes_once_and_ignores_duplicates() {
    let _e = env();
    let test_http = MemSink::http("h1");
    logger::add_system_target(&ctx(), dynarc(&test_http)).await.unwrap();
    logger::add_system_target(&ctx(), dynarc(&test_http)).await.unwrap();
    assert_eq!(test_http.inits.load(Ordering::SeqCst), 1, "a registered target is not initialized again");
    assert_eq!(logger::system_targets().len(), 1);
    assert!(logger::audit_targets().is_empty());
}

#[tokio::test]
async fn the_first_console_target_becomes_the_console_target() {
    let _e = env();
    let c1 = MemSink::console();
    let c2 = MemSink::new("second-console", TARGET_CONSOLE);
    logger::add_system_target(&ctx(), dynarc(&c1)).await.unwrap();
    logger::add_system_target(&ctx(), dynarc(&c2)).await.unwrap();
    let current = logger::CONSOLE_TGT.read().clone().unwrap();
    assert_eq!(current.string(), "console", "the first one stays");
    assert_eq!(logger::system_targets().len(), 2);
}

#[tokio::test]
async fn a_target_that_fails_to_initialize_is_not_registered() {
    let _e = env();
    let test_http = MemSink::http("h1");
    test_http.init_fails.store(true, Ordering::SeqCst);
    let error = logger::add_system_target(&ctx(), dynarc(&test_http)).await.unwrap_err();
    assert!(error.to_string().contains("cannot connect"));
    assert!(logger::system_targets().is_empty());
    test_http.init_fails.store(false, Ordering::SeqCst);
    logger::add_system_target(&ctx(), dynarc(&test_http)).await.unwrap();
    assert_eq!(logger::system_targets().len(), 1, "a retry works");
}

#[test]
fn the_list_helpers_compare_targets_by_identity() {
    let _e = env();
    let list = logger::new_targets_list();
    let log_sink = dynarc(&MemSink::http("same-name"));
    let other_log_sink = dynarc(&MemSink::http("same-name"));
    assert!(list.add_if_absent(log_sink.clone()));
    assert!(!list.add_if_absent(log_sink.clone()));
    assert!(list.add_if_absent(other_log_sink.clone()), "an equal-looking but different target is another target");
    assert!(list.contains(&log_sink) && list.contains(&other_log_sink));
    list.set(vec![other_log_sink.clone()]);
    assert!(!list.contains(&log_sink));
}

#[test]
fn current_stats_numbers_the_targets_per_type_across_both_lists() {
    let _e = env();
    let h1 = MemSink::http("h1");
    let h2 = MemSink::http("h2");
    let k = MemSink::new("k", TARGET_KAFKA);
    logger::SYSTEM_TARGETS.set(vec![dynarc(&h1), dynarc(&h2), dynarc(&k)]);
    logger::AUDIT_TARGETS.set(vec![dynarc(&MemSink::http("a1"))]);
    let stats = logger::current_stats();
    let mut keys: Vec<&String> = stats.keys().collect();
    keys.sort();
    // the per-type counter runs over system targets first and continues over the audit targets (as in Go)
    assert_eq!(keys, vec!["audit_http_2", "sys_http_0", "sys_http_1", "sys_kafka_0"]);
}

#[test]
fn split_targets_partitions_by_type() {
    let log_sink = dynarc(&MemSink::http("a"));
    let other_log_sink = dynarc(&MemSink::new("b", TARGET_KAFKA));
    let third_log_sink = dynarc(&MemSink::http("c"));
    let (http, rest) = logger::split_targets(&vec![log_sink.clone(), other_log_sink.clone(), third_log_sink.clone()], TARGET_HTTP);
    assert_eq!(http.iter().map(|item| item.string()).collect::<Vec<_>>(), vec!["a", "c"]);
    assert_eq!(rest.iter().map(|item| item.string()).collect::<Vec<_>>(), vec!["b"]);
    let (none, all) = logger::split_targets(&vec![log_sink, other_log_sink], TargetType(9));
    assert!(none.is_empty());
    assert_eq!(all.len(), 2);
}

#[test]
fn cancel_targets_cancels_every_target_in_the_background() {
    let test_http = MemSink::http("a");
    let other_http = MemSink::http("b");
    logger::cancel_targets(&vec![dynarc(&test_http), dynarc(&other_http)]);
    let deadline = Instant::now() + Duration::from_secs(5);
    while test_http.cancels.load(Ordering::SeqCst) + other_http.cancels.load(Ordering::SeqCst) < 2 {
        assert!(Instant::now() < deadline, "targets were not cancelled in time");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!((test_http.cancels.load(Ordering::SeqCst), other_http.cancels.load(Ordering::SeqCst)), (1, 1));
}

#[test]
fn target_types_print_their_names_and_unknown_values_are_marked() {
    assert_eq!(TARGET_CONSOLE.string(), "Console");
    assert_eq!(TARGET_HTTP.string(), "HTTP");
    assert_eq!(TARGET_KAFKA.string(), "Kafka");
    assert_eq!(TargetType(0).string(), "TargetType(0)");
    assert_eq!(TargetType(4).string(), "TargetType(4)");
}
