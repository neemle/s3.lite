use super::super::{MQTTArgs, new_mqtt_target};
use super::super::mqtt_functions::drive_connection;
use super::{MQTTClient, MQTTTarget, mqtt_options};
use crate::internal::{event, store};
use crate::pkg::net::parse_url;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn target_without_connection() -> Arc<MQTTTarget> {
    let args = MQTTArgs {
        enable: true,
        broker: parse_url("tcp://mqtt.example:1883").unwrap(),
        topic: "objects".into(),
        ..Default::default()
    };
    args.ensure_valid().unwrap();
    new_mqtt_target("archive", args, Arc::new(|_, _, _, _| {})).unwrap()
}

#[test]
fn mqtt_send_before_connecting_reports_not_connected() {
    let target = target_without_connection();

    let error = target.send(event::Event::default()).unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}

#[test]
fn mqtt_connection_check_before_connecting_reports_not_connected() {
    let target = target_without_connection();

    let error = target.check_active().unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}

fn queued_client(capacity: usize) -> (Arc<MQTTTarget>, rumqttc::Connection, Arc<AtomicBool>) {
    let target = target_without_connection();
    let (client, connection) = rumqttc::Client::new(mqtt_options(&target.args).unwrap(), capacity);
    let connected = Arc::new(AtomicBool::new(false));
    *target.client.lock().unwrap() = Some(Arc::new(MQTTClient::new(client, connected.clone(), false)));
    (target, connection, connected)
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

#[test]
fn mqtt_checks_the_driver_state_and_returns_offline_when_its_request_channel_is_full() {
    let (target, _connection, connected) = queued_client(1);
    assert_eq!(
        target.check_active().unwrap_err().downcast_ref(),
        Some(&store::StoreError::NotConnected)
    );
    connected.store(true, Ordering::SeqCst);
    target.check_active().unwrap();

    target.send(created_event()).unwrap();

    let error = target.send(created_event()).unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}

#[test]
fn mqtt_constructor_supplies_the_session_defaults_and_uses_the_configured_address() {
    let target = target_without_connection();
    assert_eq!(target.args.keep_alive, Duration::from_secs(10));
    assert_eq!(target.args.max_reconnect_interval, Duration::from_mins(10));
    let options = mqtt_options(&target.args).unwrap();
    assert_eq!(options.broker_address(), ("mqtt.example".to_string(), 1883));
    assert_eq!(options.keep_alive(), Duration::from_secs(10));
}

#[test]
fn a_closed_mqtt_target_does_not_accept_further_notifications() {
    let (target, _connection, connected) = queued_client(2);
    connected.store(true, Ordering::SeqCst);
    target.init_once.execute(|| Ok(())).unwrap();
    target.check_active().unwrap();

    target.close().unwrap();

    for error in [
        target.send(created_event()).unwrap_err(),
        target.check_active().unwrap_err(),
        target.init().unwrap_err(),
    ] {
        assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    }
}

#[test]
fn mqtt_options_report_a_subsecond_keep_alive_as_invalid() {
    let mut args = target_without_connection().args.clone();
    args.keep_alive = Duration::from_millis(500);

    let error = mqtt_options(&args).err().expect("the client requires at least one second");

    assert!(error.to_string().contains("keepAliveInterval"));
}

#[test]
fn mqtt_tls_uses_the_configured_broker_ca() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let ca = include_bytes!("../../../../../tests/fixtures/reference_tls/ca1.pem");
    let mut args = target_without_connection().args.clone();
    args.broker = parse_url("tls://mqtt.example:8883").unwrap();
    args.root_c_as = Some(ca.to_vec());

    let transport = mqtt_options(&args).unwrap().transport();

    let rumqttc::Transport::Tls(rumqttc::TlsConfiguration::Simple { ca: configured_ca, .. }) = transport else {
        panic!("the MQTT transport should carry the configured CA");
    };
    assert_eq!(configured_ca.as_slice(), ca);
}

#[test]
fn closing_an_mqtt_target_stops_the_driver_before_another_connection_attempt() {
    let quit = CancellationToken::new();
    let mut attempts = 0;

    drive_connection(&quit, || {
        attempts += 1;
        if attempts == 1 {
            // The broker is offline when the target is closed during its retry loop.
            quit.cancel();
            true
        } else {
            false
        }
    });

    assert_eq!(attempts, 1);
}

#[test]
fn a_timed_out_mqtt_start_releases_its_driver_before_retrying() {
    let drivers = Arc::new(std::sync::Mutex::new(Vec::new()));
    let started = Arc::clone(&drivers);
    let mut target = target_without_connection();
    Arc::get_mut(&mut target).unwrap().spawn_driver = Box::new(move |connection, session, cancellation| {
        let mut drivers = started.lock().unwrap();
        if !drivers.is_empty() {
            session.observe(rumqttc::Event::Incoming(rumqttc::Packet::ConnAck(
                rumqttc::ConnAck::new(rumqttc::ConnectReturnCode::Success, false),
            )));
        }
        drivers.push((connection, cancellation));
    });

    let timeout = target.init().unwrap_err();
    assert_eq!(timeout.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert!(drivers.lock().unwrap()[0].1.is_cancelled());
    assert!(target.client.lock().unwrap().is_none());
    assert!(!target.quit_ch.is_cancelled());

    assert!(target.is_active().unwrap());
    assert_eq!(drivers.lock().unwrap().len(), 2);
    assert!(!drivers.lock().unwrap()[1].1.is_cancelled());
    target.close().unwrap();
    assert!(drivers.lock().unwrap()[1].1.is_cancelled());
}

#[test]
fn mqtt_close_wins_over_an_acknowledgement_already_in_the_driver() {
    let (send_session, started) = std::sync::mpsc::channel();
    let mut target = target_without_connection();
    Arc::get_mut(&mut target).unwrap().spawn_driver = Box::new(move |_, session, _| {
        send_session.send(session).unwrap();
    });
    let opening = Arc::clone(&target);
    let active = std::thread::spawn(move || opening.is_active());
    let session = started.recv_timeout(std::time::Duration::from_secs(1)).unwrap();
    target.close().unwrap();

    session.observe(rumqttc::Event::Incoming(rumqttc::Packet::ConnAck(
        rumqttc::ConnAck::new(rumqttc::ConnectReturnCode::Success, false),
    )));

    let error = active.join().unwrap().unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert!(target.client.lock().unwrap().is_none());
}

#[test]
fn a_closed_mqtt_target_refuses_to_start_its_driver() {
    let target = target_without_connection();
    target.quit_ch.cancel();

    let error = target.init_mqtt().unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert!(target.client.lock().unwrap().is_none(), "no client is built for a closed target");
}
