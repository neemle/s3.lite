use super::{MQTTArgs, new_mqtt_target};
use crate::internal::event::target::test_queue_directory::QueueDirectory;
use crate::internal::{event, store};
use crate::pkg::net::parse_url;
use rumqttc::{ConnAck, ConnectReturnCode, Event, Packet, QoS, Request};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn settings() -> MQTTArgs {
    MQTTArgs {
        enable: true,
        broker: parse_url("tcp://mqtt.example:1883").unwrap(),
        topic: "archive/objects".into(),
        ..Default::default()
    }
}

#[test]
fn mqtt_queue_settings_require_an_absolute_path_and_acknowledged_delivery() {
    MQTTArgs::default().ensure_valid().unwrap();

    let relative = MQTTArgs { queue_dir: "pending-events".into(), qo_s: 1, ..settings() };
    assert!(relative.ensure_valid().unwrap_err().to_string().contains("queueDir path should be absolute"));

    let directory = QueueDirectory::new();
    let settings = MQTTArgs { queue_dir: directory.path().to_string_lossy().into_owned(), ..settings() };
    assert!(settings.ensure_valid().unwrap_err().to_string().contains("qos should be set to 1 or 2"));
}

#[test]
fn mqtt_sends_notifications_with_the_configured_topic_and_qos() {
    for (qos, expected_qos) in [(0, QoS::AtMostOnce), (1, QoS::AtLeastOnce), (2, QoS::ExactlyOnce)] {
        let args = MQTTArgs { qo_s: qos, ..settings() };
        args.ensure_valid().unwrap();
        let mut target = new_mqtt_target("archive", args, Arc::new(|_, _, _, _| {})).unwrap();
        let broker = Arc::new(Mutex::new(None));
        let started = Arc::clone(&broker);
        Arc::get_mut(&mut target).unwrap().spawn_driver = Box::new(move |connection, session, _| {
            session.observe(Event::Incoming(Packet::ConnAck(ConnAck::new(ConnectReturnCode::Success, false))));
            *started.lock().unwrap() = Some(connection);
        });
        let mut record = event::Event { event_name: event::OBJECT_CREATED_PUT, ..Default::default() };
        record.s3.bucket.name = "reports".into();
        record.s3.object.key = "daily%20archive.csv".into();

        target.save(record).unwrap();

        let mut guard = broker.lock().unwrap();
        let eventloop = &mut guard.as_mut().unwrap().eventloop;
        eventloop.clean();
        let Request::Publish(message) = eventloop.pending.pop_front().unwrap() else {
            panic!("the notification should enqueue an MQTT publish request");
        };
        assert_eq!(message.topic, "archive/objects");
        assert_eq!(message.qos, expected_qos);
        let payload: serde_json::Value = serde_json::from_slice(&message.payload).unwrap();
        assert_eq!(payload["Key"], "reports/daily archive.csv");
        assert_eq!(payload["Records"][0]["s3"]["object"]["key"], "daily%20archive.csv");
        assert_eq!((target.as_ref() as &dyn store::Target).name(), "archive:mqtt");
    }
}

#[tokio::test]
async fn mqtt_creates_its_queue_and_rejects_an_unusable_directory() {
    let directory = QueueDirectory::new();
    let args = MQTTArgs {
        queue_dir: directory.path().to_string_lossy().into_owned(),
        queue_limit: 8,
        qo_s: 1,
        max_reconnect_interval: Duration::from_secs(30),
        keep_alive: Duration::from_secs(20),
        ..settings()
    };
    args.ensure_valid().unwrap();
    let target = new_mqtt_target("archive", args.clone(), Arc::new(|_, _, _, _| {})).unwrap();
    assert!(directory.path().join("s3lite-mqtt-archive").is_dir());
    assert_eq!(target.store().unwrap().length(), 0);
    assert_eq!(target.args.keep_alive, Duration::from_secs(20));
    assert_eq!(target.args.max_reconnect_interval, Duration::from_secs(30));
    let pending = event::Event { event_name: event::OBJECT_CREATED_PUT, ..Default::default() };
    target.save(pending).unwrap();
    assert_eq!(target.store().unwrap().length(), 1);
    target.close().unwrap();

    let blocker = directory.path().join("settings.json");
    std::fs::write(&blocker, "{}").unwrap();
    let args = MQTTArgs { queue_dir: blocker.to_string_lossy().into_owned(), ..args };
    let error = new_mqtt_target("archive", args, Arc::new(|_, _, _, _| {})).err().unwrap();
    assert!(error.to_string().contains("unable to initialize the queue store of MQTT `archive`"));
}
