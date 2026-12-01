use super::super::{Target, new_target_list};
use super::TargetLookup;
use crate::internal::{event, store};
use crate::prelude::Result;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

struct RecordingTarget {
    id: event::TargetID,
    reject: bool,
    active: Option<bool>,
    checks: AtomicUsize,
    received: Mutex<Vec<String>>,
    saved: Notify,
    closes: AtomicUsize,
}

impl RecordingTarget {
    fn new(name: &str, reject: bool) -> Arc<Self> {
        Arc::new(Self {
            id: target_id(name),
            reject,
            active: Some(true),
            checks: AtomicUsize::new(0),
            received: Mutex::new(Vec::new()),
            saved: Notify::new(),
            closes: AtomicUsize::new(0),
        })
    }
}

impl Target for RecordingTarget {
    fn id(&self) -> event::TargetID {
        self.id.clone()
    }

    fn is_active(&self) -> Result<bool> {
        self.checks.fetch_add(1, Ordering::SeqCst);
        self.active.ok_or_else(|| anyhow::anyhow!("broker refused the status check"))
    }

    fn save(&self, entry: event::Event) -> Result<()> {
        self.received.lock().unwrap().push(entry.s3.object.key);
        self.saved.notify_one();
        if self.reject {
            anyhow::bail!("destination rejected the event");
        }
        Ok(())
    }

    fn send_from_store(&self, _key: store::Key) -> Result<()> {
        anyhow::bail!("this destination has no delivery queue")
    }

    fn close(&self) -> Result<()> {
        self.closes.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn store(&self) -> Option<&dyn store::Store<event::Event>> {
        None
    }
}

fn target_id(name: &str) -> event::TargetID {
    event::TargetID { id: name.to_string(), name: "webhook".into() }
}

fn created_event(key: &str) -> event::Event {
    let mut entry = event::Event {
        event_name: event::OBJECT_CREATED_PUT,
        ..Default::default()
    };
    entry.s3.bucket.name = "archive".into();
    entry.s3.object.key = key.into();
    entry
}

#[test]
fn synchronous_fanout_tracks_each_result_and_releases_removed_targets() {
    let list = new_target_list(&Ctx::background());
    let accepted = RecordingTarget::new("archive", false);
    let rejected = RecordingTarget::new("index", true);
    list.add_entry(vec![accepted.clone(), rejected.clone()]).unwrap();

    let retired = target_id("retired");
    assert!(TargetLookup::exists(list.as_ref(), &accepted.id));
    assert!(!list.exists(&retired));
    let snapshot = list.target_map();
    assert_eq!(list.targets().len(), 2);

    let duplicate = RecordingTarget::new("archive", false);
    let conflict = list.add_entry(vec![duplicate.clone()]).unwrap_err();
    assert!(conflict.to_string().contains("archive:webhook"));

    let wanted = event::new_target_id_set(&[accepted.id(), rejected.id(), retired.clone()]);
    list.deliver_entry(created_event("daily.json"), wanted, true);

    assert_eq!(*accepted.received.lock().unwrap(), ["daily.json"]);
    assert_eq!(*rejected.received.lock().unwrap(), ["daily.json"]);
    assert!(duplicate.received.lock().unwrap().is_empty());
    let stats = list.stats();
    assert_eq!(stats.total_events, 1);
    assert_eq!(stats.events_errors_total, 1);
    assert_eq!(stats.current_send_calls, 0);
    assert_eq!(stats.target_stats[&accepted.id].total_events, 1);
    assert_eq!(stats.target_stats[&accepted.id].failed_events, 0);
    assert_eq!(stats.target_stats[&rejected.id].total_events, 1);
    assert_eq!(stats.target_stats[&rejected.id].failed_events, 1);
    assert_eq!(stats.target_stats[&rejected.id].current_send_calls, 0);
    assert!(!stats.target_stats.contains_key(&retired));

    list.remove_entries(&event::new_target_id_set(&[accepted.id(), retired]));
    assert_eq!(accepted.closes.load(Ordering::SeqCst), 1);
    assert_eq!(rejected.closes.load(Ordering::SeqCst), 0);
    assert_eq!(list.list_all(), [rejected.id()]);
    assert!(snapshot.contains_key(&accepted.id));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn send_worker_drains_a_queued_notification_and_stops_on_cancellation() {
    let cancel = CancellationToken::new();
    let list = new_target_list(&Ctx::from(&cancel));
    let destination = RecordingTarget::new("archive", false);
    list.add_entry(vec![destination.clone()]).unwrap();

    let worker = tokio::spawn(list.clone().start_send_workers(1));
    list.deliver_entry(
        created_event("hourly.json"),
        event::new_target_id_set(&[destination.id()]),
        false,
    );
    tokio::time::timeout(Duration::from_secs(5), destination.saved.notified()).await.unwrap();
    cancel.cancel();
    tokio::time::timeout(Duration::from_secs(5), worker).await.unwrap().unwrap();

    assert_eq!(*destination.received.lock().unwrap(), ["hourly.json"]);
    let stats = list.stats();
    assert_eq!(stats.total_events, 1);
    assert_eq!(stats.current_queued_calls, 0);
    assert_eq!(stats.target_stats[&destination.id].current_send_calls, 0);
}

#[tokio::test]
async fn initialize_starts_default_workers_for_previously_queued_notifications() {
    let cancel = CancellationToken::new();
    let list = new_target_list(&Ctx::from(&cancel));
    let destination = RecordingTarget::new("archive", false);
    list.add_entry(vec![destination.clone()]).unwrap();
    list.deliver_entry(created_event("daily.json"), event::new_target_id_set(&[destination.id()]), false);

    let started = list.initialize(0);
    assert!(Arc::ptr_eq(&list, &started));
    assert!(list.start_once.is_completed());
    tokio::time::timeout(Duration::from_secs(5), destination.saved.notified()).await.unwrap();
    cancel.cancel();

    assert_eq!(*destination.received.lock().unwrap(), ["daily.json"]);
}

#[tokio::test]
async fn asynchronous_queue_preserves_the_oldest_notification_when_the_queue_is_full() {
    let cancel = CancellationToken::new();
    let list = new_target_list(&Ctx::from(&cancel));
    let destination = RecordingTarget::new("archive", false);
    list.add_entry(vec![destination.clone()]).unwrap();
    let targets = event::new_target_id_set(&[destination.id()]);
    let capacity = super::MAX_CONCURRENT_ASYNC_SEND;
    list.deliver_entry(created_event("oldest.json"), targets.duplicate(), false);
    for _ in 1..capacity {
        list.deliver_entry(created_event("backlog.json"), targets.duplicate(), false);
    }

    list.deliver_entry(created_event("overflow.json"), targets.duplicate(), false);

    assert_eq!(list.stats().events_skipped, 1);
    assert_eq!(list.stats().current_queued_calls, capacity as i64);
    let oldest = list.queue_rx.lock().await.try_recv().unwrap();
    assert_eq!(oldest.ev.s3.object.key, "oldest.json");

    cancel.cancel();
    list.deliver_entry(created_event("after-shutdown.json"), targets, false);

    assert_eq!(list.stats().current_queued_calls, (capacity - 1) as i64);
}

#[test]
fn a_transient_target_status_error_is_visible_for_a_required_destination() {
    use crate::internal::config::notify::check_targets_state;

    let mut required = RecordingTarget::new("archive", false);
    Arc::get_mut(&mut required).unwrap().active = None;
    let targets: [Arc<dyn Target>; 1] = [required.clone()];
    let requirements = HashMap::from([("archive".into(), true)]);

    let error = check_targets_state(&targets, &requirements).unwrap_err();

    assert_eq!(error.to_string(), "error (archive:webhook): broker refused the status check");
    assert_eq!(required.closes.load(Ordering::SeqCst), 1);
}

#[test]
fn configuration_checks_allow_optional_failures_and_close_all_targets_on_a_required_failure() {
    use crate::internal::config::notify::check_targets_state;

    let mut optional = RecordingTarget::new("optional", false);
    Arc::get_mut(&mut optional).unwrap().active = None;
    let active = RecordingTarget::new("active", false);
    let mut offline = RecordingTarget::new("offline", false);
    Arc::get_mut(&mut offline).unwrap().active = Some(false);
    let unchecked = RecordingTarget::new("unchecked", false);
    let targets: Vec<Arc<dyn Target>> = vec![
        optional.clone(), active.clone(), offline.clone(), unchecked.clone(),
    ];
    let required = HashMap::from([("active".into(), true), ("offline".into(), true)]);

    let error = check_targets_state(&targets, &required).unwrap_err().to_string();

    assert!(error.contains("offline:webhook") && error.contains("one or more targets are offline"));
    assert_eq!(optional.checks.load(Ordering::SeqCst), 1);
    assert_eq!(active.checks.load(Ordering::SeqCst), 1);
    assert_eq!(offline.checks.load(Ordering::SeqCst), 1);
    assert_eq!(unchecked.checks.load(Ordering::SeqCst), 0);
    for target in [optional, active, offline, unchecked] {
        assert_eq!(target.closes.load(Ordering::SeqCst), 1);
    }
}
