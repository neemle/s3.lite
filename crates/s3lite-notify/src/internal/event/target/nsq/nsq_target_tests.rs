use super::super::nsq_transport::{NsqClient, Producer};
use super::super::{NSQArgs, new_nsq_target};
use super::NSQTarget;
use crate::internal::{event, logger, store};
use crate::internal::event::target::test_queue_directory::QueueDirectory;
use crate::pkg::net::parse_host;
use crate::prelude::Result;
use serde_json::Value;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

fn args() -> NSQArgs {
    NSQArgs {
        enable: true,
        nsqd_address: parse_host("nsq.example:4150").unwrap(),
        topic: "objects".into(),
        ..Default::default()
    }
}

#[test]
fn sending_to_nsq_before_connecting_reports_not_connected() {
    let args = args();
    args.ensure_valid().unwrap();
    let target = new_nsq_target("archive", args, Arc::new(|_, _, _, _| {})).unwrap();

    let error = target.send(event::Event::default()).unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}

#[test]
fn nsq_queue_arguments_require_an_address_and_an_absolute_queue_directory_when_enabled() {
    NSQArgs::default().ensure_valid().unwrap();
    let mut configuration = NSQArgs { enable: true, ..Default::default() };
    assert!(configuration.ensure_valid().unwrap_err().to_string().contains("empty nsqdAddress"));

    configuration = args();
    configuration.queue_dir = "pending".into();
    assert!(configuration.ensure_valid().unwrap_err().to_string().contains("queueDir path should be absolute"));

    let directory = QueueDirectory::new();
    configuration.queue_dir = directory.path().to_string_lossy().into_owned();
    configuration.ensure_valid().unwrap();
}

#[tokio::test]
async fn nsq_opens_a_new_queue_under_its_configured_directory() {
    let directory = QueueDirectory::new();
    let mut configuration = args();
    configuration.queue_dir = directory.path().to_string_lossy().into_owned();
    let target = new_nsq_target("archive", configuration, Arc::new(|_, _, _, _| {})).unwrap();

    assert_eq!(target.store().unwrap().length(), 0);
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    target.close().unwrap();
}

#[test]
fn nsq_reports_which_target_could_not_open_its_queue() {
    let directory = QueueDirectory::new();
    let file = directory.path().join("regular-file");
    std::fs::write(&file, b"existing file").unwrap();
    let mut configuration = args();
    configuration.queue_dir = file.to_string_lossy().into_owned();

    let failure = new_nsq_target("archive", configuration, Arc::new(|_, _, _, _| {})).err().unwrap();

    assert!(failure.to_string().contains("unable to initialize the queue store of NSQ `archive`"));
}

fn created_event() -> event::Event {
    let mut entry = event::Event {
        event_name: event::OBJECT_CREATED_PUT,
        ..Default::default()
    };
    entry.s3.bucket.name = "archive".into();
    entry.s3.object.key = "daily%20report.csv".into();
    entry
}

#[derive(Default)]
struct MemoryProducer {
    ping_error: Option<io::ErrorKind>,
    fail_publish: AtomicBool,
    deliveries: Mutex<Vec<(String, Value)>>,
    stops: AtomicUsize,
}

impl NsqClient for MemoryProducer {
    fn ping(&self) -> Result<()> {
        if let Some(kind) = self.ping_error {
            return Err(io::Error::from(kind).into());
        }
        Ok(())
    }

    fn publish(&self, topic: &str, body: &[u8]) -> Result<()> {
        if self.fail_publish.load(Ordering::SeqCst) {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "publish interrupted").into());
        }
        self.deliveries
            .lock()
            .unwrap()
            .push((topic.into(), serde_json::from_slice(body)?));
        Ok(())
    }

    fn stop(&self) {
        self.stops.fetch_add(1, Ordering::SeqCst);
    }
}

fn target_with(
    broker: Arc<MemoryProducer>,
    queue: Option<Arc<dyn store::Store<event::Event>>>,
    logger: logger::LogOnce,
) -> NSQTarget {
    let mut target = NSQTarget::new("archive", args(), logger, queue);
    target.make_producer = Arc::new(move |address| {
        assert_eq!(address, "nsq.example:4150");
        broker.clone() as Producer
    });
    target
}

#[test]
fn an_nsq_save_publishes_the_configured_topic_and_decoded_object_key() {
    let broker = Arc::new(MemoryProducer::default());
    let target = target_with(broker.clone(), None, Arc::new(|_, _, _, _| {}));

    target.save(created_event()).unwrap();

    assert!(target.is_active().unwrap());
    assert!(target.store().is_none());
    assert_eq!(target.id().id, "archive");
    assert_eq!(target.id().name, "nsq");
    let deliveries = broker.deliveries.lock().unwrap();
    assert_eq!(deliveries.len(), 1);
    assert_eq!(deliveries[0].0, "objects");
    assert_eq!(deliveries[0].1["EventName"], "s3:ObjectCreated:Put");
    assert_eq!(deliveries[0].1["Key"], "archive/daily report.csv");
    assert_eq!(
        deliveries[0].1["Records"][0]["s3"]["object"]["key"],
        "daily%20report.csv"
    );
    drop(deliveries);

    target.close().unwrap();
    assert!(target.quit_ch.is_cancelled());
    assert_eq!(broker.stops.load(Ordering::SeqCst), 1);
}

#[test]
fn closing_an_nsq_target_prevents_later_delivery_and_reconnection() {
    for previously_active in [false, true] {
        let broker = Arc::new(MemoryProducer::default());
        let target = target_with(broker.clone(), None, Arc::new(|_, _, _, _| {}));
        if previously_active {
            target.save(created_event()).unwrap();
        }
        target.close().unwrap();

        let first = target.save(created_event()).unwrap_err();
        let second = target.send(created_event()).unwrap_err();
        let third = target.check_active().unwrap_err();

        for error in [first, second, third] {
            assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
        }
        assert_eq!(broker.deliveries.lock().unwrap().len(), usize::from(previously_active));
        assert_eq!(broker.stops.load(Ordering::SeqCst), usize::from(previously_active));
    }
}

#[derive(Default)]
struct MemoryQueue(Mutex<Option<event::Event>>);

impl store::Store<event::Event> for MemoryQueue {
    fn put(&self, event: event::Event) -> Result<store::Key> {
        *self.0.lock().unwrap() = Some(event);
        Ok(queued_key())
    }

    fn put_multiple(&self, _events: Vec<event::Event>) -> Result<store::Key> {
        unreachable!("NSQ saves one event at a time")
    }

    fn get_value(&self, key: &store::Key) -> Result<event::Event> {
        assert_eq!(key, &queued_key());
        self.0
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound).into())
    }

    fn get_multiple(&self, key: &store::Key) -> Result<Vec<event::Event>> {
        self.get_value(key).map(|entry| vec![entry])
    }

    fn get_raw(&self, key: &store::Key) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&self.get_value(key)?)?)
    }

    fn length(&self) -> i32 {
        i32::from(self.0.lock().unwrap().is_some())
    }

    fn list_all(&self) -> Vec<store::Key> {
        if self.length() == 0 {
            Vec::new()
        } else {
            vec![queued_key()]
        }
    }

    fn delete_key(&self, key: &store::Key) -> Result<()> {
        assert_eq!(key, &queued_key());
        self.0.lock().unwrap().take();
        Ok(())
    }

    fn open(&self) -> Result<()> {
        Ok(())
    }
}

fn queued_key() -> store::Key {
    store::Key {
        name: "notification".into(),
        item_count: 1,
        ..Default::default()
    }
}

#[test]
fn nsq_replay_keeps_failed_delivery_and_acknowledges_success_once() {
    use store::Store;

    let broker = Arc::new(MemoryProducer::default());
    let queue = Arc::new(MemoryQueue::default());
    let target = Arc::new(target_with(broker.clone(), Some(queue.clone()), Arc::new(|_, _, _, _| {})));
    let list = event::new_target_list(&s3lite_ctx::Ctx::background());
    list.add_entry(vec![target.clone()]).unwrap();

    target.save(created_event()).unwrap();
    assert_eq!(queue.length(), 1);
    assert_eq!(list.stats().target_stats[&target.id()].current_queue, 1);
    assert!(broker.deliveries.lock().unwrap().is_empty());

    broker.fail_publish.store(true, Ordering::SeqCst);
    let replay: &dyn store::Target = target.as_ref();
    assert_eq!(replay.name(), target.id().string());
    let error = replay.send_from_store(queued_key()).unwrap_err();
    assert!(error.to_string().contains("publish interrupted"));
    assert_eq!(queue.length(), 1);

    broker.fail_publish.store(false, Ordering::SeqCst);
    target.send_from_store(queued_key()).unwrap();
    target.send_from_store(queued_key()).unwrap();

    assert!(queue.list_all().is_empty());
    assert_eq!(list.stats().target_stats[&target.id()].current_queue, 0);
    let deliveries = broker.deliveries.lock().unwrap();
    assert_eq!(deliveries.len(), 1);
    assert_eq!(deliveries[0].1["Key"], "archive/daily report.csv");
}

#[test]
fn refused_nsq_bootstrap_is_reported_as_offline() {
    let broker = Arc::new(MemoryProducer {
        ping_error: Some(io::ErrorKind::ConnectionRefused),
        ..Default::default()
    });
    let logs = Arc::new(AtomicUsize::new(0));
    let count = logs.clone();
    let target = target_with(
        broker.clone(),
        None,
        Arc::new(move |_, error, _, _| {
            if error.is_some() {
                count.fetch_add(1, Ordering::SeqCst);
            }
        }),
    );

    let error = target.save(created_event()).unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert_eq!(logs.load(Ordering::SeqCst), 0);
    assert_eq!(broker.stops.load(Ordering::SeqCst), 1);
}

#[test]
fn a_closed_nsq_target_refuses_to_make_its_producer() {
    let broker = Arc::new(MemoryProducer::default());
    let target = target_with(broker.clone(), None, Arc::new(|_, _, _, _| {}));
    target.close().unwrap();

    let error = target.init_nsq().unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert_eq!(broker.stops.load(Ordering::SeqCst), 0);
    assert_eq!(broker.deliveries.lock().unwrap().len(), 0);
}

#[test]
fn an_nsq_target_refuses_an_event_whose_object_key_is_not_escaped() {
    let broker = Arc::new(MemoryProducer::default());
    let target = target_with(broker.clone(), None, Arc::new(|_, _, _, _| {}));
    target.save(created_event()).unwrap();
    let mut broken = created_event();
    broken.s3.object.key = "daily%escape.csv".into();

    let error = target.send(broken).unwrap_err();

    assert_eq!(error.to_string(), r#"invalid URL escape "%es""#);
    assert_eq!(broker.deliveries.lock().unwrap().len(), 1, "nothing is published for a broken key");
    target.close().unwrap();
}
