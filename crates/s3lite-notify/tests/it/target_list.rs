//! The target list: registration, removal, synchronous fan-out, per-target statistics, the asynchronous queue and the
//! send workers, and its answer to the bucket-rules `TargetLookup` question.
use crate::common::{ev, tid, wait_for, FakeTarget, TempDir};
use s3lite_bucket_rules::internal::event::{new_target_id_set, TargetLookup};
use s3lite_logger::internal::store::{self, Store};
use s3lite_notify::internal::event::{EventTarget, new_target_list, TargetList};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

fn list() -> (Arc<TargetList>, CancellationToken) {
    let token = CancellationToken::new();
    (new_target_list(&s3lite_ctx::Ctx::from(token.clone())), token)
}

fn as_targets(ts: &[&Arc<FakeTarget>]) -> Vec<Arc<dyn EventTarget>> {
    ts.iter().map(|target| (*target).clone() as Arc<dyn EventTarget>).collect()
}

#[test]
fn a_new_list_is_empty_and_has_zero_stats() {
    let (target_list, _t) = list();
    assert!(target_list.list_all().is_empty() && target_list.targets().is_empty() && target_list.target_map().is_empty());
    let stats = target_list.stats();
    assert_eq!((stats.total_events, stats.events_skipped, stats.current_queued_calls, stats.events_errors_total, stats.current_send_calls), (0, 0, 0, 0, 0));
    assert!(stats.target_stats.is_empty());
}

#[test]
fn add_registers_targets_and_rejects_a_duplicate_id() {
    let (target_list, _t) = list();
    let (fake_target, second_target) = (FakeTarget::new("1"), FakeTarget::new("2"));
    target_list.add_entry(as_targets(&[&fake_target, &second_target])).unwrap();
    assert!(target_list.exists(&tid("1", "fake")) && target_list.exists(&tid("2", "fake")));
    assert!(!target_list.exists(&tid("3", "fake")));
    assert!(!target_list.exists(&tid("1", "other")), "the target name is part of the identity");
    let mut ids: Vec<String> = target_list.list_all().iter().map(s3lite_notify::internal::event::TargetID::string).collect();
    ids.sort();
    assert_eq!(ids, ["1:fake", "2:fake"]);
    assert_eq!(target_list.targets().len(), 2);

    let dup = FakeTarget::new("1");
    let error = target_list.add_entry(as_targets(&[&dup])).unwrap_err().to_string();
    assert_eq!(error, "target 1:fake already exists");
    assert_eq!(target_list.list_all().len(), 2, "the rejected duplicate is not registered");
}

#[test]
fn add_stops_at_the_first_duplicate_but_keeps_what_came_before_it() {
    let (target_list, _t) = list();
    let (fake_target, second_target, dup) = (FakeTarget::new("a"), FakeTarget::new("b"), FakeTarget::new("a"));
    target_list.add_entry(as_targets(&[&fake_target])).unwrap();
    assert!(target_list.add_entry(as_targets(&[&second_target, &dup])).is_err());
    assert!(target_list.exists(&tid("b", "fake")), "targets before the duplicate were added");
}

#[test]
fn the_list_answers_the_bucket_rules_lookup_question() {
    let (target_list, _t) = list();
    target_list.add_entry(as_targets(&[&FakeTarget::new("7")])).unwrap();
    assert!(TargetLookup::exists(&*target_list, &tid("7", "fake")));
    assert!(!TargetLookup::exists(&*target_list, &tid("8", "fake")));
    let l2 = target_list;
    assert!(TargetLookup::exists(&l2, &tid("7", "fake")), "an Arc of the list is a lookup too");
}

#[test]
fn remove_closes_and_forgets_the_named_targets_only() {
    let (target_list, _t) = list();
    let (fake_target, second_target) = (FakeTarget::new("a"), FakeTarget::new("b"));
    target_list.add_entry(as_targets(&[&fake_target, &second_target])).unwrap();
    target_list.remove_entries(&new_target_id_set(&[tid("a", "fake"), tid("missing", "fake")]));
    assert_eq!(fake_target.closes.load(Ordering::SeqCst), 1);
    assert_eq!(second_target.closes.load(Ordering::SeqCst), 0);
    assert!(!target_list.exists(&tid("a", "fake")) && target_list.exists(&tid("b", "fake")));
}

#[test]
fn a_sync_send_reaches_exactly_the_selected_targets() {
    let (target_list, _t) = list();
    let (fake_target, second_target, third_target) = (FakeTarget::new("a"), FakeTarget::new("b"), FakeTarget::new("c"));
    target_list.add_entry(as_targets(&[&fake_target, &second_target, &third_target])).unwrap();
    target_list.deliver_entry(ev("photos", "cat.png"), new_target_id_set(&[tid("a", "fake"), tid("b", "fake"), tid("ghost", "fake")]), true);
    assert_eq!(fake_target.saved_keys(), ["cat.png"]);
    assert_eq!(second_target.saved_keys(), ["cat.png"]);
    assert!(third_target.saved.lock().is_empty(), "an unselected target gets nothing");
    let stats = target_list.stats();
    assert_eq!((stats.total_events, stats.events_errors_total, stats.current_send_calls), (1, 0, 0), "one send call is one event, however many targets");
    assert_eq!(stats.target_stats.len(), 3, "every registered target has a stats row, selected or not");
    assert_eq!((stats.target_stats[&tid("a", "fake")].total_events, stats.target_stats[&tid("a", "fake")].failed_events), (1, 0));
    assert_eq!(stats.target_stats[&tid("c", "fake")].total_events, 0);
}

#[test]
fn a_failing_target_is_counted_and_does_not_stop_the_others() {
    let (target_list, _t) = list();
    let (good, bad) = (FakeTarget::new("good"), FakeTarget::new("bad"));
    bad.fail.store(true, Ordering::SeqCst);
    target_list.add_entry(as_targets(&[&good, &bad])).unwrap();
    target_list.deliver_entry(ev("b", "k1"), new_target_id_set(&[tid("good", "fake"), tid("bad", "fake")]), true);
    target_list.deliver_entry(ev("b", "k2"), new_target_id_set(&[tid("good", "fake"), tid("bad", "fake")]), true);
    assert_eq!(good.saved_keys().len(), 2);
    let stats = target_list.stats();
    assert_eq!((stats.total_events, stats.events_errors_total), (2, 2));
    let bad_stat = &stats.target_stats[&tid("bad", "fake")];
    assert_eq!((bad_stat.total_events, bad_stat.failed_events, bad_stat.current_send_calls), (2, 2, 0));
    let good_stat = &stats.target_stats[&tid("good", "fake")];
    assert_eq!((good_stat.total_events, good_stat.failed_events), (2, 0));
}

#[test]
fn stats_report_the_length_of_a_targets_queue_store() {
    let directory = TempDir::new("stats-store");
    let qs = store::new_queue_store::<s3lite_bucket_rules::internal::event::Event>(&directory.path(), 100, ".event");
    qs.open().unwrap();
    qs.put(ev("b", "one")).unwrap();
    qs.put(ev("b", "two")).unwrap();
    let (target_list, _t) = list();
    let stored = FakeTarget::with_store("stored", Arc::new(qs));
    let plain = FakeTarget::new("plain");
    target_list.add_entry(as_targets(&[&stored, &plain])).unwrap();
    let stats = target_list.stats();
    assert_eq!(stats.target_stats[&tid("stored", "fake")].current_queue, 2);
    assert_eq!(stats.target_stats[&tid("plain", "fake")].current_queue, 0, "a target without a store has no queue");
}

#[test]
fn events_queued_before_the_workers_start_are_visible_in_the_stats() {
    let (target_list, _t) = list();
    let fake_target = FakeTarget::new("a");
    target_list.add_entry(as_targets(&[&fake_target])).unwrap();
    for i in 0..3 {
        target_list.deliver_entry(ev("b", &format!("k{i}")), new_target_id_set(&[tid("a", "fake")]), false);
    }
    assert_eq!(target_list.stats().current_queued_calls, 3);
    assert!(fake_target.saved.lock().is_empty(), "an async send only queues");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_send_workers_drain_the_async_queue_and_stop_with_the_list_context() {
    let (target_list, token) = list();
    let (fake_target, second_target) = (FakeTarget::new("a"), FakeTarget::new("b"));
    target_list.add_entry(as_targets(&[&fake_target, &second_target])).unwrap();
    let workers = tokio::spawn(target_list.clone().start_send_workers(3));
    for i in 0..20 {
        target_list.deliver_entry(ev("bucket", &format!("obj-{i}")), new_target_id_set(&[tid("a", "fake"), tid("b", "fake")]), false);
    }
    wait_for("both targets to receive 20 events", || fake_target.saved.lock().len() == 20 && second_target.saved.lock().len() == 20);
    let mut keys = fake_target.saved_keys();
    keys.sort();
    let mut want: Vec<String> = (0..20).map(|i| format!("obj-{i}")).collect();
    want.sort();
    assert_eq!(keys, want, "every queued event was delivered exactly once");
    // The list counts an event as sent only after every target finished saving it, and a worker takes the event off the
    // queue before that: so the last event may still be uncounted when both targets already hold it.
    wait_for("the queue to be empty and every event to be counted", || {
        let stats = target_list.stats();
        stats.current_queued_calls == 0 && stats.total_events == 20
    });

    token.cancel();
    tokio::time::timeout(std::time::Duration::from_secs(10), workers).await.expect("the workers stop when the context is cancelled").unwrap();
}

#[test]
fn after_the_context_is_cancelled_an_async_send_is_skipped_and_counts_the_queued_backlog() {
    let (target_list, token) = list();
    let fake_target = FakeTarget::new("a");
    target_list.add_entry(as_targets(&[&fake_target])).unwrap();
    for i in 0..2 {
        target_list.deliver_entry(ev("b", &format!("q{i}")), new_target_id_set(&[tid("a", "fake")]), false);
    }
    token.cancel();
    target_list.deliver_entry(ev("b", "late"), new_target_id_set(&[tid("a", "fake")]), false);
    let stats = target_list.stats();
    assert_eq!(stats.events_skipped, 2, "the ported behaviour adds the length of the queue, as the reference code does");
    assert_eq!(stats.current_queued_calls, 2, "the late event was not queued");
    assert!(fake_target.saved.lock().is_empty());
}

#[test]
fn the_target_map_names_every_registered_target() {
    let (target_list, _t) = list();
    let (first, second) = (FakeTarget::new("a"), FakeTarget::new("b"));
    target_list.add_entry(as_targets(&[&first, &second])).unwrap();
    let mut ids: Vec<String> = target_list.target_map().keys().map(|id| id.string()).collect();
    ids.sort();
    assert_eq!(ids, ["a:fake", "b:fake"]);
}

#[test]
fn an_async_send_to_a_full_queue_is_skipped_and_counted() {
    let (target_list, _t) = list();
    let fake_target = FakeTarget::new("a");
    target_list.add_entry(as_targets(&[&fake_target])).unwrap();
    let capacity = 50_000;
    for i in 0..capacity + 1 {
        target_list.deliver_entry(ev("b", &format!("k{i}")), new_target_id_set(&[tid("a", "fake")]), false);
    }
    let stats = target_list.stats();
    assert_eq!((stats.current_queued_calls, stats.events_skipped), (capacity as i64, 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn initializing_the_list_starts_its_send_workers_once() {
    let (target_list, token) = list();
    let fake_target = FakeTarget::new("a");
    target_list.add_entry(as_targets(&[&fake_target])).unwrap();
    for workers in [0, 2] {
        assert!(Arc::ptr_eq(&target_list.initialize(workers), &target_list));
    }
    for i in 0..5 {
        target_list.deliver_entry(ev("b", &format!("k{i}")), new_target_id_set(&[tid("a", "fake")]), false);
    }
    wait_for("the events to be delivered", || fake_target.saved.lock().len() == 5);
    token.cancel();
}
