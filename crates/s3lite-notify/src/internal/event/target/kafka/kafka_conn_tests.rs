use super::{KafkaArgs, new_kafka_target, offline_if_kafka_conn, parse_kafka_version};
use crate::internal::event::target::test_queue_directory::QueueDirectory;
use crate::internal::{event, store};
use crate::pkg::net::parse_host;
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::Duration;

fn settings() -> KafkaArgs {
    KafkaArgs {
        enable: true,
        brokers: vec![parse_host("events.example:9092").unwrap()],
        topic: "archive".into(),
        ..Default::default()
    }
}

#[test]
fn kafka_version_validation_accepts_numeric_versions_and_rejects_missing_components() {
    for version in ["3.7.0", "0.10.2.0"] {
        parse_kafka_version(version).unwrap();
    }
    for version in ["3.7", "3..1", "3.7.rc1", "3.7.0.0.1"] {
        assert_eq!(
            parse_kafka_version(version).unwrap_err().to_string(),
            format!("invalid version `{version}`")
        );
    }
}

#[test]
fn kafka_reports_invalid_configured_versions_before_it_needs_a_broker() {
    let errors = Arc::new(Mutex::new(Vec::new()));
    let records = errors.clone();
    let args = KafkaArgs {
        version: "latest".into(),
        ..settings()
    };
    let target = new_kafka_target(
        "archive",
        args,
        Arc::new(move |_, err, id, _| {
            records.lock().push((id.to_owned(), err.unwrap().to_string()));
        }),
    )
    .unwrap();

    let error = target.is_active().unwrap_err();

    assert_eq!(error.to_string(), "invalid version `latest`");
    assert_eq!(
        *errors.lock(),
        [("archive:kafka".into(), "invalid version `latest`".into())]
    );
}

#[test]
fn kafka_maps_broker_unavailability_to_the_queue_retry_error() {
    for broker_error in [
        "LeaderNotAvailable",
        "Connection error: connection refused",
        "Retry exceeded deadline",
    ] {
        let error = offline_if_kafka_conn(anyhow::anyhow!(broker_error));
        assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    }
    let rejected = s3lite_kafka::KafkaError::NoPartitions("archive".into());
    assert!(
        offline_if_kafka_conn(rejected.into())
            .downcast_ref::<s3lite_kafka::KafkaError>()
            .is_some()
    );
}

#[tokio::test]
async fn kafka_disk_queues_save_single_notifications_and_flush_enabled_batches() {
    for batch_size in [1, 2] {
        let directory = QueueDirectory::new();
        let args = KafkaArgs {
            queue_dir: directory.path().to_string_lossy().into_owned(),
            queue_limit: 4,
            batch_size,
            batch_commit_timeout: if batch_size == 1 {
                Duration::ZERO
            } else {
                Duration::from_hours(1)
            },
            ..settings()
        };
        args.ensure_valid().unwrap();
        let target = new_kafka_target("archive", args, Arc::new(|_, _, _, _| {})).unwrap();
        target.quit_ch.cancel();
        for name in ["object-a", "object-b"] {
            let mut item = event::Event {
                event_name: event::OBJECT_CREATED_PUT,
                ..Default::default()
            };
            item.s3.bucket.name = "archive".into();
            item.s3.object.key = name.into();
            target.save(item).unwrap();
        }
        if let Some(batch) = &target.batch {
            assert_eq!(batch.length(), 2);
            assert_eq!(target.store().unwrap().length(), 0);
        }
        target.close().unwrap();

        let queue = target.store().unwrap();
        let keys = queue.list_all();
        assert_eq!(keys.len(), 2 / batch_size as usize);
        let stored: Vec<_> = keys
            .iter()
            .flat_map(|key| queue.get_multiple(key).unwrap())
            .map(|event| event.s3.object.key)
            .collect();
        assert_eq!(stored, ["object-a", "object-b"]);
    }
}

#[test]
fn kafka_reports_an_unopenable_queue_before_starting_its_replayer() {
    let directory = QueueDirectory::new();
    let obstacle = directory.path().join("occupied");
    std::fs::write(&obstacle, b"existing file").unwrap();
    let args = KafkaArgs {
        queue_dir: obstacle.to_string_lossy().into_owned(),
        ..settings()
    };

    let error = new_kafka_target("archive", args, Arc::new(|_, _, _, _| {}))
        .err()
        .unwrap();

    assert!(
        error
            .to_string()
            .contains("unable to initialize the queue store of Kafka `archive`")
    );
    assert_eq!(std::fs::read(obstacle).unwrap(), b"existing file");
}

#[test]
fn kafka_save_reports_initial_broker_unavailability_as_offline() {
    use super::super::producer::ConnectFailure;
    use std::io::{Error, ErrorKind};

    let reports = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&reports);
    let mut target = new_kafka_target("archive", settings(), Arc::new(move |_, error, _, _| {
        recorded.lock().push(error.unwrap().to_string());
    })).unwrap();
    Arc::get_mut(&mut target).unwrap().connect = Box::new(|_| Err(ConnectFailure {
        error: Error::from(ErrorKind::ConnectionRefused).into(),
        offline: true,
    }));
    let mut entry = event::Event {
        event_name: event::OBJECT_CREATED_PUT,
        ..Default::default()
    };
    entry.s3.bucket.name = "archive".into();
    entry.s3.object.key = "notification.jpg".into();

    let error = target.save(entry).unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert!(reports.lock().is_empty());
}

#[test]
fn kafka_save_reports_an_unavailable_publish_leader_as_offline() {
    use super::super::producer::NotificationProducer;

    struct LeaderUnavailable;

    impl NotificationProducer for LeaderUnavailable {
        fn deliver(&self, topic: &str, _key: &[u8], _data: Vec<u8>) -> crate::prelude::Result<()> {
            assert_eq!(topic, "archive");
            Err(anyhow::anyhow!("LeaderNotAvailable"))
        }
    }

    let mut target = new_kafka_target("archive", settings(), Arc::new(|_, _, _, _| {})).unwrap();
    Arc::get_mut(&mut target).unwrap().connect = Box::new(|_| Ok(Arc::new(LeaderUnavailable)));
    let mut entry = event::Event { event_name: event::OBJECT_CREATED_PUT, ..Default::default() };
    entry.s3.bucket.name = "archive".into();
    entry.s3.object.key = "notification.jpg".into();

    let error = target.save(entry).unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}
