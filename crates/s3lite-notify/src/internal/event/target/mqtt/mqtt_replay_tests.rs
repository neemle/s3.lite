use super::super::{MQTTArgs, new_mqtt_target};
use super::{MQTTClient, MQTTTarget, mqtt_options};
use crate::internal::{event, store};
use crate::pkg::net::parse_url;
use crate::prelude::Result;
use std::io;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, mpsc};
use rumqttc::{Event, Outgoing, Packet, PubAck, PubComp, PubRec, QoS};
use store::Store;

#[derive(Default)]
struct ReplayQueue(Mutex<Option<event::Event>>);

impl Store<event::Event> for ReplayQueue {
    fn put(&self, event: event::Event) -> Result<store::Key> {
        *self.0.lock().unwrap() = Some(event);
        Ok(queued_key())
    }

    fn put_multiple(&self, _events: Vec<event::Event>) -> Result<store::Key> {
        unreachable!("MQTT queues individual events")
    }

    fn get_value(&self, key: &store::Key) -> Result<event::Event> {
        assert_eq!(key, &queued_key());
        self.0.lock().unwrap().clone().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound).into())
    }

    fn get_multiple(&self, _key: &store::Key) -> Result<Vec<event::Event>> {
        unreachable!("MQTT replays individual events")
    }

    fn get_raw(&self, _key: &store::Key) -> Result<Vec<u8>> {
        unreachable!("MQTT replay reads the stored event")
    }

    fn length(&self) -> i32 {
        i32::from(self.0.lock().unwrap().is_some())
    }

    fn list_all(&self) -> Vec<store::Key> {
        if self.length() == 0 { Vec::new() } else { vec![queued_key()] }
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
    store::Key { name: "notification".into(), item_count: 1, ..Default::default() }
}

fn replay_target(qos: u8) -> (Arc<MQTTTarget>, Arc<ReplayQueue>, rumqttc::Connection) {
    let args = MQTTArgs {
        enable: true,
        broker: parse_url("tcp://mqtt.example:1883").unwrap(),
        topic: "objects".into(),
        qo_s: qos,
        ..Default::default()
    };
    let mut target = new_mqtt_target("archive", args, Arc::new(|_, _, _, _| {})).unwrap();
    let queue = Arc::new(ReplayQueue::default());
    let mut entry = event::Event { event_name: event::OBJECT_CREATED_PUT, ..Default::default() };
    entry.s3.bucket.name = "archive".into();
    entry.s3.object.key = "daily.csv".into();
    queue.put(entry).unwrap();
    Arc::get_mut(&mut target).unwrap().store = Some(queue.clone());
    let (client, connection) = rumqttc::Client::new(mqtt_options(&target.args).unwrap(), 1);
    let connected = Arc::new(AtomicBool::new(true));
    *target.client.lock().unwrap() = Some(Arc::new(MQTTClient::new(client, connected, true)));
    target.init_once.execute(|| Ok(())).unwrap();
    (target, queue, connection)
}

#[test]
fn mqtt_replay_keeps_an_event_when_the_broker_never_acknowledges_it() {
    let (target, queue, _connection) = replay_target(1);

    let error = (target.as_ref() as &dyn store::Target).send_from_store(queued_key()).unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert_eq!(queue.get_value(&queued_key()).unwrap().s3.object.key, "daily.csv");
}

#[test]
fn mqtt_replay_releases_qos_one_and_two_only_on_broker_completion() {
    let (target, _queue, _connection) = replay_target(1);
    let client = target.client.lock().unwrap().clone().unwrap();
    let session = &client.session;

    let receipt = session.submit(QoS::AtLeastOnce, || Ok(())).unwrap();
    session.observe(Event::Outgoing(Outgoing::Publish(1)));
    assert_eq!(receipt.try_recv(), Err(mpsc::TryRecvError::Empty));
    session.observe(Event::Incoming(Packet::PubAck(PubAck::new(1))));
    assert_eq!(receipt.try_recv(), Ok(()));
    session.observe(Event::Incoming(Packet::PubAck(PubAck::new(1))));

    let receipt = session.submit(QoS::ExactlyOnce, || Ok(())).unwrap();
    session.observe(Event::Outgoing(Outgoing::Publish(2)));
    session.observe(Event::Incoming(Packet::PubAck(PubAck::new(1))));
    session.observe(Event::Incoming(Packet::PubRec(PubRec::new(2))));
    assert_eq!(receipt.try_recv(), Err(mpsc::TryRecvError::Empty));
    session.observe(Event::Incoming(Packet::PubComp(PubComp::new(2))));
    assert_eq!(receipt.try_recv(), Ok(()));
}

#[test]
fn mqtt_replay_waits_for_the_in_flight_event_before_accepting_the_next() {
    let (target, _queue, _connection) = replay_target(1);
    let client = target.client.lock().unwrap().clone().unwrap();
    let session = &client.session;
    let receipt = session.submit(QoS::AtLeastOnce, || Ok(())).unwrap();
    session.observe(Event::Outgoing(Outgoing::Publish(4)));

    let refused = session.submit(QoS::AtLeastOnce, || unreachable!("a durable publish is in flight")).unwrap_err();
    assert_eq!(refused.downcast_ref(), Some(&store::StoreError::NotConnected));
    session.observe(Event::Incoming(Packet::PubAck(PubAck::new(4))));

    assert_eq!(receipt.try_recv(), Ok(()));
    let next = session.submit(QoS::AtLeastOnce, || Ok(())).unwrap();
    target.close().unwrap();
    assert_eq!(next.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    let offline = session.submit(QoS::AtLeastOnce, || unreachable!("the durable driver has stopped")).unwrap_err();
    assert_eq!(offline.downcast_ref(), Some(&store::StoreError::NotConnected));
}

#[test]
fn mqtt_replay_releases_the_waiter_as_an_error_when_the_target_closes() {
    let (target, queue, _connection) = replay_target(1);
    let client = target.client.lock().unwrap().clone().unwrap();
    let receipt = client.session.submit(QoS::AtLeastOnce, || Ok(())).unwrap();
    client.session.observe(Event::Outgoing(Outgoing::Publish(1)));

    target.close().unwrap();

    assert_eq!(receipt.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    assert_eq!(queue.length(), 1);
}

#[test]
fn a_closed_mqtt_target_does_not_write_new_events_to_its_disk_queue() {
    let (target, queue, _connection) = replay_target(1);
    let mut new_event = queue.get_value(&queued_key()).unwrap();
    new_event.s3.object.key = "after-reload.csv".into();
    target.close().unwrap();

    let error = target.save(new_event).unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert_eq!(queue.get_value(&queued_key()).unwrap().s3.object.key, "daily.csv");
}
