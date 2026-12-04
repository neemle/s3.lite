use super::{KafkaArgs, publish_batch, replay_queue};
use super::super::kafka_conn::{new_kafka_target, producer_config};
use super::super::{KafkaArgsProducer, KafkaArgsSASL, KafkaArgsTLS};
use crate::internal::{event, store};
use crate::internal::event::target::test_queue_directory::QueueDirectory;
use crate::pkg::net::parse_host;
use crate::prelude::Result;
use std::io;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use store::Store;

#[path = "kafka_delivery_tests.rs"]
mod delivery_tests;

fn args() -> KafkaArgs {
    KafkaArgs {
        enable: true,
        brokers: vec![parse_host("broker.example:9092").unwrap()],
        topic: "objects".into(),
        ..Default::default()
    }
}

fn created_object(key: &str) -> event::Event {
    let mut record = event::Event {
        event_name: event::OBJECT_CREATED_PUT,
        ..Default::default()
    };
    record.s3.bucket.name = "archive".into();
    record.s3.object.key = key.into();
    record
}

#[test]
fn kafka_target_passes_only_enabled_security_options_to_the_producer() {
    let mut settings = args();
    let plain = producer_config(&settings);
    assert_eq!(plain.brokers, ["broker.example:9092"]);
    assert!(plain.tls.is_none());
    assert!(plain.sasl.is_none());
    assert_eq!(plain.compression, s3lite_kafka::Compression::None);
    assert_eq!(plain.deadline, Duration::from_secs(5));

    settings.sasl = KafkaArgsSASL {
        enable: true,
        user: "events".into(),
        password: "fixture-password".into(),
        mechanism: "sha512".into(),
    };
    settings.tls = KafkaArgsTLS {
        enable: true,
        client_tls_cert: "notify-client.pem".into(),
        client_tls_key: "notify-client.key".into(),
        ..Default::default()
    };
    settings.producer = KafkaArgsProducer { compression: "GZIP".into(), ..Default::default() };

    let secured = producer_config(&settings);

    let sasl = secured.sasl.unwrap();
    assert_eq!(sasl.mechanism, s3lite_kafka::SaslMechanism::ScramSha512);
    assert_eq!(sasl.username, "events");
    assert_eq!(sasl.password, "fixture-password");
    let tls = secured.tls.unwrap();
    assert!(!tls.skip_verify);
    assert_eq!(tls.client_cert_file, "notify-client.pem");
    assert_eq!(tls.client_key_file, "notify-client.key");
    assert_eq!(secured.compression, s3lite_kafka::Compression::Gzip);
}

#[test]
fn kafka_requires_brokers_and_a_batch_before_accepting_a_batch_timeout() {
    let mut settings = KafkaArgs::default();
    settings.ensure_valid().unwrap();
    settings.enable = true;
    assert_eq!(settings.ensure_valid().unwrap_err().to_string(), "no broker address found");

    let directory = QueueDirectory::new();
    settings = args();
    settings.queue_dir = directory.path().to_string_lossy().into_owned();
    settings.batch_size = 1;
    settings.batch_commit_timeout = Duration::from_secs(30);
    assert!(settings.ensure_valid().unwrap_err().to_string().contains("batch size > 1"));
}

#[test]
fn kafka_delivery_before_initializing_the_target_reports_offline() {
    let target = new_kafka_target("archive", args(), Arc::new(|_, _, _, _| {})).unwrap();
    assert_eq!(target.name(), "archive:kafka");
    assert!(target.store().is_none());
    assert!(target.batch.is_none());

    for error in [
        target.check_active().unwrap_err(),
        target.send(created_object("hourly.json")).unwrap_err(),
        target.send_multiple(vec![created_object("hourly.json")]).unwrap_err(),
    ] {
        assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    }
    target.close().unwrap();
    assert!(target.quit_ch.is_cancelled());
}

#[test]
fn kafka_batch_uses_decoded_event_keys_and_stops_at_the_first_failed_publish() {
    let records = ["logs%2Fpart+01.json", "logs%2Fpart%2B02.json", "logs%2Fpart+03.json"]
        .into_iter()
        .map(created_object)
        .collect();
    let mut deliveries = Vec::new();

    let error = publish_batch(records, |key, bytes| {
        let key = std::str::from_utf8(key).unwrap().to_owned();
        let payload: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(payload["Key"], key);
        assert_eq!(payload["Records"].as_array().unwrap().len(), 1);
        deliveries.push(key);
        if deliveries.len() == 2 {
            return Err(io::Error::from(io::ErrorKind::ConnectionReset).into());
        }
        Ok(())
    })
    .unwrap_err();

    assert_eq!(error.downcast_ref::<io::Error>().unwrap().kind(), io::ErrorKind::ConnectionReset);
    assert_eq!(deliveries, ["archive/logs/part 01.json", "archive/logs/part+02.json"]);
}

#[derive(Default)]
struct ReplayQueue {
    entry: Mutex<Option<(store::Key, Vec<event::Event>)>>,
    deletes: AtomicUsize,
    reject_writes: AtomicBool,
    // The queue lives on disk: reading an entry or removing it can fail on its own, and neither failure
    // is the entry being gone.
    reject_reads: AtomicBool,
    reject_deletes: AtomicBool,
}

impl Store<event::Event> for ReplayQueue {
    fn put(&self, entry: event::Event) -> Result<store::Key> {
        self.put_multiple(vec![entry])
    }

    fn put_multiple(&self, entries: Vec<event::Event>) -> Result<store::Key> {
        anyhow::ensure!(!self.reject_writes.load(Ordering::SeqCst), "queue limit exceeded");
        let key = store::Key {
            name: "persisted".into(),
            item_count: i32::try_from(entries.len()).unwrap(),
            ..Default::default()
        };
        *self.entry.lock().unwrap() = Some((key.clone(), entries));
        Ok(key)
    }

    fn get_value(&self, key: &store::Key) -> Result<event::Event> {
        self.get_multiple(key)?
            .into_iter()
            .next()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound).into())
    }

    fn get_multiple(&self, key: &store::Key) -> Result<Vec<event::Event>> {
        if self.reject_reads.load(Ordering::SeqCst) {
            return Err(anyhow::anyhow!("the entry of the queue cannot be read"));
        }
        let entry = self.entry.lock().unwrap();
        let Some((stored_key, entries)) = entry.as_ref() else {
            return Err(io::Error::from(io::ErrorKind::NotFound).into());
        };
        assert_eq!(key, stored_key);
        Ok(entries.clone())
    }

    fn get_raw(&self, key: &store::Key) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&self.get_multiple(key)?)?)
    }

    fn length(&self) -> i32 {
        i32::from(self.entry.lock().unwrap().is_some())
    }

    fn list_all(&self) -> Vec<store::Key> {
        self.entry.lock().unwrap().iter().map(|(key, _)| key.clone()).collect()
    }

    fn delete_key(&self, key: &store::Key) -> Result<()> {
        if self.reject_deletes.load(Ordering::SeqCst) {
            return Err(anyhow::anyhow!("the entry of the queue cannot be removed"));
        }
        let (stored_key, _) = self.entry.lock().unwrap().take().expect("entry to acknowledge");
        assert_eq!(key, &stored_key);
        self.deletes.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn open(&self) -> Result<()> {
        Ok(())
    }
}

#[test]
fn kafka_discards_a_replay_entry_with_an_invalid_batch_count_without_publishing_it() {
    let key = store::parse_key("unknown:pending.event");
    let queue = ReplayQueue { entry: Mutex::new(Some((key.clone(), Vec::new()))), ..Default::default() };

    replay_queue(
        &queue,
        &key,
        |_| panic!("invalid batch metadata must never be read as one event"),
        |_| panic!("invalid batch metadata must never be read as a batch"),
    ).unwrap();

    assert!(queue.list_all().is_empty());
    assert_eq!(queue.deletes.load(Ordering::SeqCst), 1);
}

#[test]
fn kafka_close_reports_a_failed_final_batch_and_can_retry_the_pending_event() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let recorded = reports.clone();
    let log: crate::internal::logger::LogOnce = Arc::new(move |_, error, id, _| {
        recorded.lock().unwrap().push((id.to_owned(), error.unwrap().to_string()));
    });
    let mut target = new_kafka_target("archive", args(), log).unwrap();
    let queue = Arc::new(ReplayQueue { reject_writes: AtomicBool::new(true), ..Default::default() });
    let target_fields = Arc::get_mut(&mut target).unwrap();
    target_fields.store = Some(queue.clone());
    target_fields.batch = Some(store::new_batch(store::BatchConfig {
        limit: 2,
        store: Some(queue.clone()),
        commit_timeout: Duration::from_hours(1),
        log: None,
    }));
    target.save(created_object("pending.json")).unwrap();

    let result = target.close();

    assert_eq!(result.unwrap_err().to_string(), "queue limit exceeded");
    assert_eq!(*reports.lock().unwrap(), [("archive:kafka".into(), "queue limit exceeded".into())]);
    assert!(target.quit_ch.is_cancelled());
    assert_eq!(target.batch.as_ref().unwrap().length(), 1);
    assert_eq!(queue.length(), 0);
    queue.reject_writes.store(false, Ordering::SeqCst);
    target.close().unwrap();
    let keys = queue.list_all();
    assert_eq!(keys.len(), 1);
    assert_eq!(queue.get_value(&keys[0]).unwrap().s3.object.key, "pending.json");
}

#[test]
fn kafka_replay_acknowledges_a_single_stored_event_once() {
    let queue = ReplayQueue::default();
    let key = queue.put(created_object("daily.json")).unwrap();

    replay_queue(
        &queue,
        &key,
        |record| {
            assert_eq!(record.s3.object.key, "daily.json");
            assert_eq!(queue.length(), 1);
            Ok(())
        },
        |_| panic!("a single event followed the batch route"),
    )
    .unwrap();
    replay_queue(
        &queue,
        &key,
        |_| panic!("an acknowledged event was replayed"),
        |_| panic!("an acknowledged event was replayed"),
    )
    .unwrap();

    assert_eq!(queue.length(), 0);
    assert_eq!(queue.deletes.load(Ordering::SeqCst), 1);
}

#[test]
fn kafka_replay_keeps_the_entire_batch_until_delivery_succeeds() {
    let queue = ReplayQueue::default();
    let key = queue
        .put_multiple(vec![created_object("daily-1.json"), created_object("daily-2.json")])
        .unwrap();

    let error = replay_queue(&queue, &key, |_| panic!("batch followed the single event route"), |records| {
        assert_eq!(records.len(), 2);
        Err(io::Error::from(io::ErrorKind::ConnectionReset).into())
    })
    .unwrap_err();
    assert_eq!(error.downcast_ref::<io::Error>().unwrap().kind(), io::ErrorKind::ConnectionReset);
    assert_eq!(queue.list_all(), [key.clone()]);

    let mut delivered = Vec::new();
    replay_queue(&queue, &key, |_| panic!("batch followed the single event route"), |records| {
        publish_batch(records, |key, _| {
            delivered.push(std::str::from_utf8(key).unwrap().to_owned());
            Ok(())
        })
    })
    .unwrap();
    assert_eq!(delivered, ["archive/daily-1.json", "archive/daily-2.json"]);
    assert_eq!(queue.length(), 0);
    assert_eq!(queue.deletes.load(Ordering::SeqCst), 1);
}

// A queue entry that cannot be read is not an entry that is gone: the replay reports the failure of the store
// and publishes nothing, so the entry stays for the next attempt.
#[test]
fn kafka_replay_reports_a_stored_event_the_queue_cannot_read() {
    let queue = ReplayQueue { reject_reads: AtomicBool::new(true), ..Default::default() };
    let key = queue.put(created_object("daily.json")).unwrap();

    let error = replay_queue(&queue, &key, |_| panic!("an unreadable entry was delivered"), |_| panic!("an unreadable entry was delivered as a batch")).unwrap_err();

    assert_eq!(error.to_string(), "the entry of the queue cannot be read");
    assert_eq!(queue.length(), 1, "the entry stays for the next replay");
    assert_eq!(queue.deletes.load(Ordering::SeqCst), 0);
}

// The same for a batch: the batch route reads the entry with the batch reader, and its failure is reported
// before any event of the batch is published.
#[test]
fn kafka_replay_reports_a_stored_batch_the_queue_cannot_read() {
    let queue = ReplayQueue { reject_reads: AtomicBool::new(true), ..Default::default() };
    let key = queue.put_multiple(vec![created_object("daily-1.json"), created_object("daily-2.json")]).unwrap();

    let error = replay_queue(&queue, &key, |_| panic!("a single event was delivered"), |_| panic!("an unreadable batch was delivered")).unwrap_err();

    assert_eq!(error.to_string(), "the entry of the queue cannot be read");
    assert_eq!(queue.length(), 1);
}

// A delivered event whose queue entry cannot be removed ends the replay with the failure of the store: the
// target must not claim the event is settled while it is still queued for another replay.
#[test]
fn kafka_replay_reports_a_delivered_event_the_queue_cannot_remove() {
    let queue = ReplayQueue { reject_deletes: AtomicBool::new(true), ..Default::default() };
    let key = queue.put(created_object("daily.json")).unwrap();

    let error = replay_queue(&queue, &key, |record| {
        assert_eq!(record.s3.object.key, "daily.json");
        Ok(())
    }, |_| panic!("a single event followed the batch route")).unwrap_err();

    assert_eq!(error.to_string(), "the entry of the queue cannot be removed");
    assert_eq!(queue.length(), 1, "the acknowledged event is still in the queue");
}

#[test]
fn a_kafka_batch_is_refused_when_an_object_key_is_not_escaped() {
    let sent = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&sent);

    let error = publish_batch(vec![created_object("ok.csv"), created_object("daily%escape.csv")], move |_key, _data| {
        seen.store(true, Ordering::SeqCst);
        Ok(())
    })
    .unwrap_err();

    assert_eq!(error.to_string(), r#"invalid URL escape "%es""#);
    assert!(!sent.load(Ordering::SeqCst), "the batch is refused before the first publish");
}
