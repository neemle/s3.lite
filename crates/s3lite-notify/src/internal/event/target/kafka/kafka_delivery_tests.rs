use super::{args, created_object};
use super::super::super::producer::{ConnectFailure, Connection, NotificationProducer};
use crate::internal::event::target::kafka::new_kafka_target;
use crate::internal::event::target::test_queue_directory::QueueDirectory;
use crate::internal::{event, store};
use crate::prelude::Result;
use s3lite_logger::internal::store::Store;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

struct Broker {
    expected: Mutex<VecDeque<(&'static str, Result<()>)>>,
}

impl Broker {
    fn expect(messages: impl IntoIterator<Item = (&'static str, Result<()>)>) -> Arc<Self> {
        Arc::new(Self { expected: Mutex::new(messages.into_iter().collect()) })
    }

    fn assert_finished(&self) {
        assert!(self.expected.lock().unwrap().is_empty());
    }
}

impl NotificationProducer for Broker {
    fn deliver(&self, topic: &str, key: &[u8], data: Vec<u8>) -> Result<()> {
        let (expected_key, outcome) = self.expected.lock().unwrap().pop_front().unwrap();
        assert_eq!(topic, "objects");
        assert_eq!(key, expected_key.as_bytes());
        let payload: serde_json::Value = serde_json::from_slice(&data).unwrap();
        assert_eq!(payload["Key"], expected_key);
        assert_eq!(payload["Records"].as_array().unwrap().len(), 1);
        outcome
    }
}

#[test]
fn kafka_delivers_a_single_keyed_notification_after_setting_up_the_producer() {
    let mut settings = args();
    settings.version = "3.7.0".into();
    settings.ensure_valid().unwrap();
    let broker = Broker::expect([("archive/daily archive.jpg", Ok(()))]);
    let connected = Arc::clone(&broker);
    let mut target = new_kafka_target("archive", settings, Arc::new(|_, _, _, _| {})).unwrap();
    Arc::get_mut(&mut target).unwrap().connect = Box::new(move |config| {
        assert_eq!(config.brokers, ["broker.example:9092"]);
        Ok(Arc::clone(&connected) as Connection)
    });

    assert!(target.is_active().unwrap());
    target.save(created_object("daily%20archive.jpg")).unwrap();
    broker.assert_finished();
    target.close().unwrap();
    assert_eq!(target.check_active().unwrap_err().downcast_ref(), Some(&store::StoreError::NotConnected));
}

#[test]
fn kafka_replay_keeps_a_failed_batch_and_removes_it_only_after_every_event_is_delivered() {
    let directory = QueueDirectory::new();
    let queue = store::new_queue_store::<event::Event>(&directory.path().to_string_lossy(), 8, event::STORE_EXTENSION);
    queue.open().unwrap();
    let first = created_object("first.jpg");
    let second = created_object("second.jpg");
    let batch = queue.put_multiple(vec![first, second]).unwrap();
    let broker = Broker::expect([
        ("archive/first.jpg", Err(anyhow::anyhow!("LeaderNotAvailable"))),
        ("archive/first.jpg", Ok(())),
        ("archive/second.jpg", Ok(())),
        ("archive/single.jpg", Ok(())),
    ]);
    let connected = Arc::clone(&broker);
    let mut target = new_kafka_target("archive", args(), Arc::new(|_, _, _, _| {})).unwrap();
    let target_mut = Arc::get_mut(&mut target).unwrap();
    target_mut.store = Some(Arc::new(queue));
    target_mut.connect = Box::new(move |_| Ok(Arc::clone(&connected) as Connection));

    let replay = target.as_ref() as &dyn store::Target;
    assert_eq!(replay.name(), "archive:kafka");
    let queue = target.store().unwrap();
    let error = replay.send_from_store(batch.clone()).unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert_eq!(queue.length(), 1);
    replay.send_from_store(batch.clone()).unwrap();
    assert_eq!(queue.length(), 0);
    replay.send_from_store(batch).unwrap();

    target.save(created_object("single.jpg")).unwrap();
    let [single]: [_; 1] = queue.list_all().try_into().unwrap();
    replay.send_from_store(single).unwrap();
    assert_eq!(queue.length(), 0);
    broker.assert_finished();
}

#[test]
fn kafka_logs_a_producer_configuration_error_with_its_target_id() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&log);
    let mut target = new_kafka_target("archive", args(), Arc::new(move |_, error, id, _| {
        recorded.lock().unwrap().push((id.to_string(), error.unwrap().to_string()));
    })).unwrap();
    Arc::get_mut(&mut target).unwrap().connect = Box::new(|_| Err(ConnectFailure {
        error: s3lite_kafka::KafkaError::Config("TLS settings are invalid".into()).into(),
        offline: false,
    }));

    let error = target.is_active().unwrap_err();
    assert!(error.is::<s3lite_kafka::KafkaError>());
    assert_eq!(*log.lock().unwrap(), [("archive:kafka".into(), error.to_string())]);
}
