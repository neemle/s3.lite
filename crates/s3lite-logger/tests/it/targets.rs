//! The target registry: registration, statistics, grouping and cancellation.
use crate::common::{ctx, env, MemSink};
use s3lite_logger::internal::logger::target::loggertypes::{TargetConsole, TargetHTTP, TargetKafka, TargetType};
use s3lite_logger::internal::logger::{self as logger, LogSink};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn dynarc(s: &Arc<MemSink>) -> Arc<dyn LogSink> {
    s.clone()
}

#[tokio::test]
async fn add_system_target_initializes_once_and_ignores_duplicates() {
    let _e = env();
    let t = MemSink::http("h1");
    logger::AddSystemTarget(&ctx(), dynarc(&t)).await.unwrap();
    logger::AddSystemTarget(&ctx(), dynarc(&t)).await.unwrap();
    assert_eq!(t.inits.load(Ordering::SeqCst), 1, "a registered target is not initialized again");
    assert_eq!(logger::SystemTargets().len(), 1);
    assert!(logger::AuditTargets().is_empty());
}

#[tokio::test]
async fn the_first_console_target_becomes_the_console_target() {
    let _e = env();
    let c1 = MemSink::console();
    let c2 = MemSink::new("second-console", TargetConsole);
    logger::AddSystemTarget(&ctx(), dynarc(&c1)).await.unwrap();
    logger::AddSystemTarget(&ctx(), dynarc(&c2)).await.unwrap();
    let cur = logger::consoleTgt.read().clone().unwrap();
    assert_eq!(cur.String(), "console", "the first one stays");
    assert_eq!(logger::SystemTargets().len(), 2);
}

#[tokio::test]
async fn a_target_that_fails_to_initialize_is_not_registered() {
    let _e = env();
    let t = MemSink::http("h1");
    t.init_fails.store(true, Ordering::SeqCst);
    let err = logger::AddSystemTarget(&ctx(), dynarc(&t)).await.unwrap_err();
    assert!(err.to_string().contains("cannot connect"));
    assert!(logger::SystemTargets().is_empty());
    t.init_fails.store(false, Ordering::SeqCst);
    logger::AddSystemTarget(&ctx(), dynarc(&t)).await.unwrap();
    assert_eq!(logger::SystemTargets().len(), 1, "a retry works");
}

#[test]
fn the_list_helpers_compare_targets_by_identity() {
    let _e = env();
    let list = logger::newTargetsList();
    let a = dynarc(&MemSink::http("same-name"));
    let b = dynarc(&MemSink::http("same-name"));
    assert!(list.addIfAbsent(a.clone()));
    assert!(!list.addIfAbsent(a.clone()));
    assert!(list.addIfAbsent(b.clone()), "an equal-looking but different target is another target");
    assert!(list.contains(&a) && list.contains(&b));
    assert_eq!(logger::targetsList::indexOf(&list.get(), &b), 1);
    list.set(vec![b.clone()]);
    assert!(!list.contains(&a));
    assert_eq!(logger::targetsList::indexOf(&list.get(), &a), -1);
}

#[test]
fn current_stats_numbers_the_targets_per_type_across_both_lists() {
    let _e = env();
    let h1 = MemSink::http("h1");
    let h2 = MemSink::http("h2");
    let k = MemSink::new("k", TargetKafka);
    logger::systemTargets.set(vec![dynarc(&h1), dynarc(&h2), dynarc(&k)]);
    logger::auditTargets.set(vec![dynarc(&MemSink::http("a1"))]);
    let stats = logger::CurrentStats();
    let mut keys: Vec<&String> = stats.keys().collect();
    keys.sort();
    // the per-type counter runs over system targets first and continues over the audit targets (as in Go)
    assert_eq!(keys, vec!["audit_http_2", "sys_http_0", "sys_http_1", "sys_kafka_0"]);
}

#[test]
fn split_targets_partitions_by_type() {
    let a = dynarc(&MemSink::http("a"));
    let b = dynarc(&MemSink::new("b", TargetKafka));
    let c = dynarc(&MemSink::http("c"));
    let (http, rest) = logger::splitTargets(&vec![a.clone(), b.clone(), c.clone()], TargetHTTP);
    assert_eq!(http.iter().map(|t| t.String()).collect::<Vec<_>>(), vec!["a", "c"]);
    assert_eq!(rest.iter().map(|t| t.String()).collect::<Vec<_>>(), vec!["b"]);
    let (none, all) = logger::splitTargets(&vec![a, b], TargetType(9));
    assert!(none.is_empty());
    assert_eq!(all.len(), 2);
}

#[test]
fn cancel_targets_cancels_every_target_in_the_background() {
    let a = MemSink::http("a");
    let b = MemSink::http("b");
    logger::cancelTargets(&vec![dynarc(&a), dynarc(&b)]);
    let deadline = Instant::now() + Duration::from_secs(5);
    while a.cancels.load(Ordering::SeqCst) + b.cancels.load(Ordering::SeqCst) < 2 {
        assert!(Instant::now() < deadline, "targets were not cancelled in time");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!((a.cancels.load(Ordering::SeqCst), b.cancels.load(Ordering::SeqCst)), (1, 1));
}

#[test]
fn target_types_print_their_names_and_unknown_values_are_marked() {
    assert_eq!(TargetConsole.String(), "Console");
    assert_eq!(TargetHTTP.String(), "HTTP");
    assert_eq!(TargetKafka.String(), "Kafka");
    assert_eq!(TargetType(0).String(), "TargetType(0)");
    assert_eq!(TargetType(4).String(), "TargetType(4)");
}
