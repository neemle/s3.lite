//! The MQTT target against an in-process broker that speaks MQTT 3.1.1 (the packet codec of `rumqttc`): connecting with
//! credentials, publishing at QoS 0, 1 and 2, a refused login, an unreachable broker and the persistent queue.
//!
//! Not verified against a real broker: TLS and websocket transports (the target builds the default TLS configuration and
//! never reaches a handshake in these tests), retained messages and session resumption.
use crate::it_tests::common::{clean, dead_addr, ev, install_crypto_provider, is_not_connected, wait_for, TempDir};
use bytes::BytesMut;
use parking_lot::Mutex;
use rumqttc::{ConnAck, ConnectReturnCode, Packet, PubAck, PubComp, PubRec, QoS};
use s3lite_kernel::domain::kernel::net as xnet;
use crate::internal::event::target::{self, MQTTArgs, MQTTTarget};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

const MAX_PACKET: usize = 1 << 20;

/// One message the broker received.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Received {
    topic: String,
    qos: u8,
    payload: Vec<u8>,
}

struct Broker {
    address: String,
    received: Arc<Mutex<Vec<Received>>>,
    /// `(user, password)` of every CONNECT.
    logins: Arc<Mutex<Vec<(String, String)>>>,
    /// The return code of every CONNACK.
    refuse_with: Arc<Mutex<ConnectReturnCode>>,
    /// Every connection that was accepted.
    connections: Arc<Mutex<Vec<TcpStream>>>,
    /// New connections are dropped at once when this is false.
    accepting: Arc<std::sync::atomic::AtomicBool>,
}

impl Broker {
    fn start() -> Broker {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let broker = Broker {
            address: listener.local_addr().unwrap().to_string(),
            received: Arc::default(),
            logins: Arc::default(),
            refuse_with: Arc::new(Mutex::new(ConnectReturnCode::Success)),
            connections: Arc::default(),
            accepting: Arc::new(std::sync::atomic::AtomicBool::new(true)),
        };
        let (received, logins, refuse_with) = (broker.received.clone(), broker.logins.clone(), broker.refuse_with.clone());
        let (connections, accepting) = (broker.connections.clone(), broker.accepting.clone());
        std::thread::spawn(move || {
            for connection in listener.incoming().flatten() {
                if !accepting.load(std::sync::atomic::Ordering::SeqCst) {
                    continue;
                }
                connections.lock().push(connection.try_clone().unwrap());
                let (received, logins, refuse_with) = (received.clone(), logins.clone(), refuse_with.clone());
                std::thread::spawn(move || serve(connection, &received, &logins, &refuse_with));
            }
        });
        broker
    }

    /// Drops every connection and accepts no new one.
    fn go_away(&self) {
        self.accepting.store(false, std::sync::atomic::Ordering::SeqCst);
        for connection in self.connections.lock().drain(..) {
            let _ = connection.shutdown(std::net::Shutdown::Both);
        }
    }
}

fn send(connection: &mut TcpStream, packet: &Packet) -> bool {
    let mut buffer = BytesMut::new();
    packet.write(&mut buffer, MAX_PACKET).unwrap();
    connection.write_all(&buffer).is_ok()
}

fn answer_for(packet: Packet, received: &Mutex<Vec<Received>>, logins: &Mutex<Vec<(String, String)>>, refuse_with: &Mutex<ConnectReturnCode>) -> Option<Packet> {
    match packet {
        Packet::Connect(connect) => {
            let (user, password) = connect.login.map(|login| (login.username, login.password)).unwrap_or_default();
            logins.lock().push((user, password));
            Some(Packet::ConnAck(ConnAck::new(*refuse_with.lock(), false)))
        }
        Packet::Publish(publish) => {
            received.lock().push(Received { topic: publish.topic.clone(), qos: publish.qos as u8, payload: publish.payload.to_vec() });
            match publish.qos {
                QoS::AtMostOnce => None,
                QoS::AtLeastOnce => Some(Packet::PubAck(PubAck::new(publish.pkid))),
                QoS::ExactlyOnce => Some(Packet::PubRec(PubRec::new(publish.pkid))),
            }
        }
        Packet::PubRel(release) => Some(Packet::PubComp(PubComp::new(release.pkid))),
        Packet::PingReq => Some(Packet::PingResp),
        _ => None,
    }
}

fn serve(mut connection: TcpStream, received: &Mutex<Vec<Received>>, logins: &Mutex<Vec<(String, String)>>, refuse_with: &Mutex<ConnectReturnCode>) {
    let mut buffer = BytesMut::new();
    let mut chunk = [0_u8; 4096];
    loop {
        while let Ok(packet) = Packet::read(&mut buffer, MAX_PACKET) {
            if matches!(packet, Packet::Disconnect) {
                return;
            }
            let Some(answer) = answer_for(packet, received, logins, refuse_with) else {
                continue;
            };
            if !send(&mut connection, &answer) {
                return;
            }
        }
        match connection.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(count) => buffer.extend_from_slice(&chunk[..count]),
        }
    }
}

fn quiet() -> s3lite_logger::internal::logger::LogOnce {
    Arc::new(|_ctx, _err, _id, _kind| {})
}

fn args_for(address: &str, qos: u8) -> MQTTArgs {
    MQTTArgs { enable: true, broker: xnet::parse_url(&format!("tcp://{address}")).unwrap(), topic: "events".to_string(), qo_s: qos, ..Default::default() }
}

fn target_for(address: &str, qos: u8, tweak: impl FnOnce(&mut MQTTArgs)) -> Arc<MQTTTarget> {
    let mut args = args_for(address, qos);
    tweak(&mut args);
    target::new_mqtt_target("1", args, quiet()).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_event_is_published_with_the_qos_of_the_target() {
    let _e = clean();
    let broker = Broker::start();
    for qos in [0_u8, 1, 2] {
        let target = target_for(&broker.address, qos, |_| {});
        assert_eq!(target.name(), "1:mqtt");
        assert!(target.store().is_none());
        assert!(target.is_active().unwrap());
        target.save(ev("photos", "holiday%20pics/cat.png")).unwrap();
        wait_for("the message", || broker.received.lock().iter().any(|message| message.qos == qos));
        target.close().unwrap();
    }
    let first = broker.received.lock()[0].clone();
    assert_eq!(first.topic, "events");
    let record: serde_json::Value = serde_json::from_slice(&first.payload).unwrap();
    assert_eq!(record["Key"], "photos/holiday pics/cat.png");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_credentials_are_sent_with_the_connect_packet() {
    let _e = clean();
    let broker = Broker::start();
    let target = target_for(&broker.address, 1, |args| {
        args.user = "events".to_string();
        args.password = "s3cret".to_string();
        args.keep_alive = Duration::from_secs(30);
        args.max_reconnect_interval = Duration::from_secs(60);
    });
    assert!(target.is_active().unwrap());
    assert_eq!(broker.logins.lock()[0], ("events".to_string(), "s3cret".to_string()));
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_login_leaves_the_target_not_connected() {
    let _e = clean();
    let broker = Broker::start();
    *broker.refuse_with.lock() = ConnectReturnCode::BadUserNamePassword;
    let target = target_for(&broker.address, 1, |_| {});
    let error = target.is_active().unwrap_err();
    assert!(is_not_connected(&error), "{error}");
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_broker_nobody_listens_at_is_not_connected_and_a_save_says_so() {
    let _e = clean();
    let target = target_for(&dead_addr(), 1, |_| {});
    assert!(is_not_connected(&target.save(ev("b", "k")).unwrap_err()));
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tls_broker_address_selects_the_tls_transport() {
    let _e = clean();
    install_crypto_provider();
    let broker = Broker::start();
    let mut args = args_for(&broker.address, 1);
    args.broker = xnet::parse_url(&format!("ssl://{}", broker.address)).unwrap();
    let target = target::new_mqtt_target("2", args, quiet()).unwrap();
    assert!(is_not_connected(&target.is_active().unwrap_err()), "a plain broker does not complete a TLS handshake");
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_a_queue_directory_events_are_stored_and_replayed_to_the_broker() {
    let _e = clean();
    let broker = Broker::start();
    let directory = TempDir::new("mqtt");
    let target = target_for(&broker.address, 1, |args| args.queue_dir = directory.path());
    assert!(target.store().is_some());
    target.save(ev("b", "queued")).unwrap();
    wait_for("the replay", || !broker.received.lock().is_empty());
    let missing = s3lite_logger::internal::store::Key { name: "gone".to_string(), extension: s3lite_bucket_rules::internal::event::STORE_EXTENSION.to_string(), item_count: 1, compress: false };
    target.send_from_store(missing).unwrap();
    target.close().unwrap();
}

#[test]
fn a_queue_directory_that_cannot_be_opened_is_an_error() {
    let _e = clean();
    let directory = TempDir::new("mqtt-file");
    let blocker = directory.0.join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    let mut args = args_for("127.0.0.1:1", 1);
    args.queue_dir = blocker.to_string_lossy().to_string();
    let error = target::new_mqtt_target("4", args, quiet()).err().expect("the queue cannot be opened").to_string();
    assert!(error.starts_with("unable to initialize the queue store of MQTT `4`"), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_key_with_a_broken_escape_is_an_error_of_the_save() {
    let _e = clean();
    let broker = Broker::start();
    let target = target_for(&broker.address, 1, |_| {});
    assert!(target.save(ev("b", "100%")).is_err());
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_broker_that_goes_away_makes_the_target_not_connected_and_a_full_buffer_says_so() {
    let _e = clean();
    let broker = Broker::start();
    let target = target_for(&broker.address, 1, |_| {});
    assert!(target.is_active().unwrap());
    broker.go_away();
    wait_for("the lost connection to be noticed", || target.check_active().is_err_and(|error| is_not_connected(&error)));
    let refused = (0..200).map(|index| target.send(ev("b", &format!("k{index}")))).find_map(Result::err);
    assert!(is_not_connected(&refused.expect("a connection that is down buffers a few requests and then refuses")));
    target.close().unwrap();
}

#[test]
fn a_target_that_was_never_used_closes_quietly() {
    let _e = clean();
    target_for("127.0.0.1:1", 1, |_| {}).close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_full_queue_refuses_the_next_event_and_an_offline_broker_keeps_the_stored_ones() {
    let _e = clean();
    let directory = TempDir::new("mqtt-full");
    let target = target_for(&dead_addr(), 1, |args| {
        args.queue_dir = directory.path();
        args.queue_limit = 1;
    });
    // no replay may run in the background: the test drives the replay of the stored event itself
    target.quit_ch.cancel();
    target.save(ev("b", "one")).unwrap();
    assert!(target.save(ev("b", "two")).unwrap_err().to_string().contains("limit"));
    let key = target.store().unwrap().list_all().pop().unwrap();
    assert!(target.send_from_store(key).is_err());
    assert_eq!(target.store().unwrap().length(), 1, "an event that could not be sent stays queued");
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_broker_address_that_does_not_parse_is_refused_by_the_check_and_by_the_start() {
    let _e = clean();
    let mut args = args_for("127.0.0.1:1", 1);
    args.broker = xnet::URL { scheme: "tcp".to_string(), host: "[::1".to_string(), ..Default::default() };
    assert!(args.ensure_valid().is_err());
    let target = target::new_mqtt_target("6", args, quiet()).unwrap();
    assert!(target.is_active().is_err());
}
