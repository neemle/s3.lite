//! The target list: registration, removal, synchronous fan-out, per-target statistics, the asynchronous queue and the
//! send workers, and its answer to the bucket-rules `TargetLookup` question.
use crate::common::{ev, tid, wait_for, FakeTarget, TempDir};
use s3lite_bucket_rules::internal::event::{NewTargetIDSet, TargetLookup};
use s3lite_logger::internal::store::{self, Store};
use s3lite_notify::internal::event::{EventTarget, NewTargetList, TargetList};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

fn list() -> (Arc<TargetList>, CancellationToken) {
    let token = CancellationToken::new();
    (NewTargetList(&s3lite_ctx::Ctx::from(token.clone())), token)
}

fn as_targets(ts: &[&Arc<FakeTarget>]) -> Vec<Arc<dyn EventTarget>> {
    ts.iter().map(|t| (*t).clone() as Arc<dyn EventTarget>).collect()
}

#[test]
fn a_new_list_is_empty_and_has_zero_stats() {
    let (l, _t) = list();
    assert!(l.List().is_empty() && l.Targets().is_empty() && l.TargetMap().is_empty());
    let s = l.Stats();
    assert_eq!((s.TotalEvents, s.EventsSkipped, s.CurrentQueuedCalls, s.EventsErrorsTotal, s.CurrentSendCalls), (0, 0, 0, 0, 0));
    assert!(s.TargetStats.is_empty());
}

#[test]
fn add_registers_targets_and_rejects_a_duplicate_id() {
    let (l, _t) = list();
    let (a, b) = (FakeTarget::new("1"), FakeTarget::new("2"));
    l.Add(as_targets(&[&a, &b])).unwrap();
    assert!(l.Exists(&tid("1", "fake")) && l.Exists(&tid("2", "fake")));
    assert!(!l.Exists(&tid("3", "fake")));
    assert!(!l.Exists(&tid("1", "other")), "the target name is part of the identity");
    let mut ids: Vec<String> = l.List().iter().map(s3lite_notify::internal::event::TargetID::String).collect();
    ids.sort();
    assert_eq!(ids, ["1:fake", "2:fake"]);
    assert_eq!(l.Targets().len(), 2);

    let dup = FakeTarget::new("1");
    let err = l.Add(as_targets(&[&dup])).unwrap_err().to_string();
    assert_eq!(err, "target 1:fake already exists");
    assert_eq!(l.List().len(), 2, "the rejected duplicate is not registered");
}

#[test]
fn add_stops_at_the_first_duplicate_but_keeps_what_came_before_it() {
    let (l, _t) = list();
    let (a, b, dup) = (FakeTarget::new("a"), FakeTarget::new("b"), FakeTarget::new("a"));
    l.Add(as_targets(&[&a])).unwrap();
    assert!(l.Add(as_targets(&[&b, &dup])).is_err());
    assert!(l.Exists(&tid("b", "fake")), "targets before the duplicate were added");
}

#[test]
fn the_list_answers_the_bucket_rules_lookup_question() {
    let (l, _t) = list();
    l.Add(as_targets(&[&FakeTarget::new("7")])).unwrap();
    assert!(TargetLookup::Exists(&*l, &tid("7", "fake")));
    assert!(!TargetLookup::Exists(&*l, &tid("8", "fake")));
    let l2 = l;
    assert!(TargetLookup::Exists(&l2, &tid("7", "fake")), "an Arc of the list is a lookup too");
}

#[test]
fn remove_closes_and_forgets_the_named_targets_only() {
    let (l, _t) = list();
    let (a, b) = (FakeTarget::new("a"), FakeTarget::new("b"));
    l.Add(as_targets(&[&a, &b])).unwrap();
    l.Remove(&NewTargetIDSet(&[tid("a", "fake"), tid("missing", "fake")]));
    assert_eq!(a.closes.load(Ordering::SeqCst), 1);
    assert_eq!(b.closes.load(Ordering::SeqCst), 0);
    assert!(!l.Exists(&tid("a", "fake")) && l.Exists(&tid("b", "fake")));
}

#[test]
fn a_sync_send_reaches_exactly_the_selected_targets() {
    let (l, _t) = list();
    let (a, b, c) = (FakeTarget::new("a"), FakeTarget::new("b"), FakeTarget::new("c"));
    l.Add(as_targets(&[&a, &b, &c])).unwrap();
    l.Send(ev("photos", "cat.png"), NewTargetIDSet(&[tid("a", "fake"), tid("b", "fake"), tid("ghost", "fake")]), true);
    assert_eq!(a.saved_keys(), ["cat.png"]);
    assert_eq!(b.saved_keys(), ["cat.png"]);
    assert!(c.saved.lock().is_empty(), "an unselected target gets nothing");
    let s = l.Stats();
    assert_eq!((s.TotalEvents, s.EventsErrorsTotal, s.CurrentSendCalls), (1, 0, 0), "one send call is one event, however many targets");
    assert_eq!(s.TargetStats.len(), 3, "every registered target has a stats row, selected or not");
    assert_eq!((s.TargetStats[&tid("a", "fake")].TotalEvents, s.TargetStats[&tid("a", "fake")].FailedEvents), (1, 0));
    assert_eq!(s.TargetStats[&tid("c", "fake")].TotalEvents, 0);
}

#[test]
fn a_failing_target_is_counted_and_does_not_stop_the_others() {
    let (l, _t) = list();
    let (good, bad) = (FakeTarget::new("good"), FakeTarget::new("bad"));
    bad.fail.store(true, Ordering::SeqCst);
    l.Add(as_targets(&[&good, &bad])).unwrap();
    l.Send(ev("b", "k1"), NewTargetIDSet(&[tid("good", "fake"), tid("bad", "fake")]), true);
    l.Send(ev("b", "k2"), NewTargetIDSet(&[tid("good", "fake"), tid("bad", "fake")]), true);
    assert_eq!(good.saved_keys().len(), 2);
    let s = l.Stats();
    assert_eq!((s.TotalEvents, s.EventsErrorsTotal), (2, 2));
    let bad_stat = &s.TargetStats[&tid("bad", "fake")];
    assert_eq!((bad_stat.TotalEvents, bad_stat.FailedEvents, bad_stat.CurrentSendCalls), (2, 2, 0));
    let good_stat = &s.TargetStats[&tid("good", "fake")];
    assert_eq!((good_stat.TotalEvents, good_stat.FailedEvents), (2, 0));
}

#[test]
fn stats_report_the_length_of_a_targets_queue_store() {
    let dir = TempDir::new("stats-store");
    let qs = store::NewQueueStore::<s3lite_bucket_rules::internal::event::Event>(&dir.path(), 100, ".event");
    qs.Open().unwrap();
    qs.Put(ev("b", "one")).unwrap();
    qs.Put(ev("b", "two")).unwrap();
    let (l, _t) = list();
    let stored = FakeTarget::with_store("stored", Arc::new(qs));
    let plain = FakeTarget::new("plain");
    l.Add(as_targets(&[&stored, &plain])).unwrap();
    let s = l.Stats();
    assert_eq!(s.TargetStats[&tid("stored", "fake")].CurrentQueue, 2);
    assert_eq!(s.TargetStats[&tid("plain", "fake")].CurrentQueue, 0, "a target without a store has no queue");
}

#[test]
fn events_queued_before_the_workers_start_are_visible_in_the_stats() {
    let (l, _t) = list();
    let a = FakeTarget::new("a");
    l.Add(as_targets(&[&a])).unwrap();
    for i in 0..3 {
        l.Send(ev("b", &format!("k{i}")), NewTargetIDSet(&[tid("a", "fake")]), false);
    }
    assert_eq!(l.Stats().CurrentQueuedCalls, 3);
    assert!(a.saved.lock().is_empty(), "an async send only queues");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_send_workers_drain_the_async_queue_and_stop_with_the_list_context() {
    let (l, token) = list();
    let (a, b) = (FakeTarget::new("a"), FakeTarget::new("b"));
    l.Add(as_targets(&[&a, &b])).unwrap();
    let workers = tokio::spawn(l.clone().startSendWorkers(3));
    for i in 0..20 {
        l.Send(ev("bucket", &format!("obj-{i}")), NewTargetIDSet(&[tid("a", "fake"), tid("b", "fake")]), false);
    }
    wait_for("both targets to receive 20 events", || a.saved.lock().len() == 20 && b.saved.lock().len() == 20);
    let mut keys = a.saved_keys();
    keys.sort();
    let mut want: Vec<String> = (0..20).map(|i| format!("obj-{i}")).collect();
    want.sort();
    assert_eq!(keys, want, "every queued event was delivered exactly once");
    // The list counts an event as sent only after every target finished saving it, and a worker takes the event off the
    // queue before that: so the last event may still be uncounted when both targets already hold it.
    wait_for("the queue to be empty and every event to be counted", || {
        let stats = l.Stats();
        stats.CurrentQueuedCalls == 0 && stats.TotalEvents == 20
    });

    token.cancel();
    tokio::time::timeout(std::time::Duration::from_secs(10), workers).await.expect("the workers stop when the context is cancelled").unwrap();
}

#[test]
fn after_the_context_is_cancelled_an_async_send_is_skipped_and_counts_the_queued_backlog() {
    let (l, token) = list();
    let a = FakeTarget::new("a");
    l.Add(as_targets(&[&a])).unwrap();
    for i in 0..2 {
        l.Send(ev("b", &format!("q{i}")), NewTargetIDSet(&[tid("a", "fake")]), false);
    }
    token.cancel();
    l.Send(ev("b", "late"), NewTargetIDSet(&[tid("a", "fake")]), false);
    let s = l.Stats();
    assert_eq!(s.EventsSkipped, 2, "the ported behaviour adds the length of the queue, as the Go code does");
    assert_eq!(s.CurrentQueuedCalls, 2, "the late event was not queued");
    assert!(a.saved.lock().is_empty());
}
