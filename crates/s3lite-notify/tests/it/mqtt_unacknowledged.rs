//! A queued event whose publish the broker never acknowledges, and settings that only the start of a target meets.
use crate::common::{clean, dead_addr, ev, install_crypto_provider, is_not_connected, TempDir};
use bytes::BytesMut;
use parking_lot::Mutex;
use rumqttc::{ConnAck, ConnectReturnCode, Packet, PubAck};
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_notify::internal::event::target::{self, MQTTArgs, MQTTTarget};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

const MAX_PACKET: usize = 1 << 20;

/// The login is accepted and every publish is acknowledged with the identifier of another one.
fn answer_for(packet: Packet, published: &Mutex<usize>) -> Option<Packet> {
    match packet {
        Packet::Connect(_) => Some(Packet::ConnAck(ConnAck::new(ConnectReturnCode::Success, false))),
        Packet::Publish(publish) => {
            *published.lock() += 1;
            Some(Packet::PubAck(PubAck::new(publish.pkid.wrapping_add(1))))
        }
        Packet::PingReq => Some(Packet::PingResp),
        _ => None,
    }
}

fn serve(mut connection: TcpStream, published: &Mutex<usize>) -> Option<()> {
    let mut buffer = BytesMut::new();
    let mut chunk = [0_u8; 4096];
    loop {
        while let Ok(packet) = Packet::read(&mut buffer, MAX_PACKET) {
            let Some(answer) = answer_for(packet, published) else { continue };
            let mut reply = BytesMut::new();
            answer.write(&mut reply, MAX_PACKET).ok()?;
            connection.write_all(&reply).ok()?;
        }
        let count = connection.read(&mut chunk).ok().filter(|count| *count > 0)?;
        buffer.extend_from_slice(&chunk[..count]);
    }
}

fn target_of(broker: &str, tweak: impl FnOnce(&mut MQTTArgs)) -> anyhow::Result<Arc<MQTTTarget>> {
    let broker = xnet::parse_url(broker).unwrap();
    let mut args = MQTTArgs { enable: true, broker, topic: "events".to_string(), qo_s: 1, ..Default::default() };
    tweak(&mut args);
    target::new_mqtt_target("unacknowledged", args, Arc::new(|_ctx, _err, _id, _kind| {}))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unacknowledged_publish_keeps_its_place_and_nothing_else_is_sent() {
    let _e = clean();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let published: Arc<Mutex<usize>> = Arc::default();
    let count = published.clone();
    std::thread::spawn(move || {
        for connection in listener.incoming().flatten() {
            serve(connection, &count);
        }
    });
    let directory = TempDir::new("unacknowledged");
    let target = target_of(&format!("tcp://{address}"), |args| args.queue_dir = directory.path()).unwrap();
    target.save(ev("photos", "cat.png")).unwrap();
    let key = target.store().unwrap().list_all().remove(0);
    for _ in 0..2 {
        let error = target.send_from_store(key.clone()).unwrap_err();
        assert!(is_not_connected(&error), "{error}");
    }
    assert_eq!(*published.lock(), 1);
    assert_eq!(target.store().unwrap().length(), 1);
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_private_authority_is_used_for_a_tls_broker() {
    let _e = clean();
    install_crypto_provider();
    let authority = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/ca1.pem")).unwrap();
    let target = target_of(&format!("ssl://{}", dead_addr()), |args| args.root_c_as = Some(authority)).unwrap();
    let error = target.is_active().unwrap_err();
    assert!(is_not_connected(&error), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_keep_alive_out_of_range_stops_the_start() {
    let _e = clean();
    let outcome = target_of(&format!("tcp://{}", dead_addr()), |args| args.keep_alive = std::time::Duration::from_millis(500))
        .and_then(|target| target.is_active());
    let error = outcome.unwrap_err().to_string();
    assert!(error.contains("keepAliveInterval"), "{error}");
}
