use super::{DriverConnection, drive_session, spawn_connection_driver};
use crate::internal::event::target::mqtt::MQTTClient;
use rumqttc::{ConnAck, ConnectReturnCode, ConnectionError, Event, Packet, QoS};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

struct Broker {
    connected: Arc<AtomicBool>,
    events: VecDeque<(bool, Option<Result<Event, ConnectionError>>)>,
    discarded: usize,
}

impl DriverConnection for Broker {
    fn next_event(&mut self) -> Option<Result<Event, ConnectionError>> {
        let (connected, event) = self.events.pop_front().unwrap();
        assert_eq!(self.connected.load(Ordering::SeqCst), connected);
        event
    }

    fn discard_pending_requests(&mut self) {
        self.discarded += 1;
    }
}

#[test]
fn mqtt_driver_discards_durable_pending_requests_when_it_loses_the_broker() {
    for durable in [false, true] {
        let options = rumqttc::MqttOptions::new("archive", "mqtt.example", 1883);
        let (client, _connection) = rumqttc::Client::new(options, 1);
        let connected = Arc::new(AtomicBool::new(false));
        let client = MQTTClient::new(client, connected.clone(), durable);
        let mut broker = Broker {
            connected,
            events: VecDeque::from([
                (false, Some(Ok(Event::Incoming(Packet::ConnAck(ConnAck::new(ConnectReturnCode::Success, false)))))),
                (true, Some(Err(ConnectionError::NetworkTimeout))),
                (false, None),
            ]),
            discarded: 0,
        };
        let mut backed_off = 0;
        let quit = CancellationToken::new();

        drive_session(&quit, &client.session, &mut broker, || backed_off += 1);

        assert_eq!(broker.discarded, usize::from(durable));
        assert_eq!(backed_off, 1);
        assert!(!client.is_connection_open());
        assert!(broker.events.is_empty());
    }
}

#[test]
fn the_native_mqtt_driver_discards_old_requests_and_events_before_disk_replay() {
    let options = rumqttc::MqttOptions::new("archive", "mqtt.example", 1883);
    let (client, mut connection) = rumqttc::Client::new(options, 2);
    client.try_publish("archive/events", QoS::AtLeastOnce, false, b"queued notification").unwrap();
    connection.eventloop.clean();
    assert_eq!(connection.eventloop.pending.len(), 1);
    connection.eventloop.state.events.push_back(Event::Incoming(Packet::ConnAck(
        ConnAck::new(ConnectReturnCode::Success, false),
    )));

    DriverConnection::discard_pending_requests(&mut connection);

    assert!(connection.eventloop.pending.is_empty());
    assert!(connection.eventloop.state.events.is_empty());
}

#[test]
fn cancelling_the_mqtt_driver_before_its_first_poll_releases_the_delivery_waiter() {
    let options = rumqttc::MqttOptions::new("archive", "mqtt.example", 1883);
    let (client, connection) = rumqttc::Client::new(options, 1);
    let client = MQTTClient::new(client, Arc::new(AtomicBool::new(true)), true);
    let receipt = client.session.submit(QoS::AtLeastOnce, || Ok(())).unwrap();
    let quit = CancellationToken::new();
    quit.cancel();

    spawn_connection_driver(connection, client.session.clone(), quit);

    assert_eq!(receipt.recv_timeout(Duration::from_secs(1)), Err(std::sync::mpsc::RecvTimeoutError::Disconnected));
    assert!(!client.is_connection_open());
}

#[test]
fn a_durable_mqtt_publish_is_refused_while_the_broker_is_not_connected() {
    let options = rumqttc::MqttOptions::new("archive", "mqtt.example", 1883);
    let (client, _connection) = rumqttc::Client::new(options, 1);
    let client = MQTTClient::new(client, Arc::new(AtomicBool::new(false)), true);

    let error = client.publish("archive/events", QoS::AtLeastOnce, b"notification".to_vec()).unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&crate::internal::store::StoreError::NotConnected));
}

#[test]
fn a_durable_mqtt_publish_is_refused_when_its_event_loop_is_gone() {
    // The driver owns the event loop. Once it has ended the request cannot even be queued, so the durable path must
    // report the target as offline instead of waiting for an acknowledgement that can never arrive.
    let options = rumqttc::MqttOptions::new("archive", "mqtt.example", 1883);
    let (client, connection) = rumqttc::Client::new(options, 1);
    drop(connection);
    let client = MQTTClient::new(client, Arc::new(AtomicBool::new(true)), true);

    let error = client.publish("archive/events", QoS::AtLeastOnce, b"notification".to_vec()).unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&crate::internal::store::StoreError::NotConnected));
}
