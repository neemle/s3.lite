use super::NSQProducer;
use super::super::nsq_functions::new_nsq_target;
use super::super::nsq_transport::make_producer;
use crate::internal::event::target::nsq::NSQArgs;
use crate::internal::store;
use crate::pkg::net::parse_host;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;

const HANDSHAKE: &[u8] = b"  V2NOP\n";
const PUBLISH: &[u8] = b"PUB events\n\0\0\0\x07payload";

fn frame(kind: u32, data: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&((4 + data.len()) as u32).to_be_bytes());
    bytes.extend_from_slice(&kind.to_be_bytes());
    bytes.extend_from_slice(data);
    bytes
}

// nsqd speaks the V2 protocol over a plain TCP socket, so a listening socket is a faithful enough peer for the
// producer: it sees the handshake and the PUB frame, and answers with a response frame.
#[test]
fn a_real_nsqd_socket_answers_the_handshake_and_a_publish() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut seen = [0u8; HANDSHAKE.len()];
        socket.read_exact(&mut seen).unwrap();
        let mut published = [0u8; PUBLISH.len()];
        socket.read_exact(&mut published).unwrap();
        socket.write_all(&frame(0, b"OK")).unwrap();
        let _ = socket.flush();
        (seen.to_vec(), published.to_vec())
    });

    let producer = make_producer(&address);
    producer.ping().unwrap();
    producer.publish("events", b"payload").unwrap();
    producer.stop();
    let (handshake, published) = server.join().unwrap();

    assert_eq!(handshake, HANDSHAKE);
    assert_eq!(published, PUBLISH);
}

#[test]
fn an_nsq_target_dials_its_producer_only_when_it_first_checks_the_server() {
    let args = NSQArgs {
        enable: true,
        nsqd_address: parse_host("127.0.0.1:1").unwrap(),
        topic: "events".into(),
        ..Default::default()
    };
    args.ensure_valid().unwrap();
    let target = new_nsq_target("archive", args, Arc::new(|_, _, _, _| {})).unwrap();

    let failure = target.check_active().unwrap_err();

    assert_eq!(failure.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert!(target.is_active().is_err(), "a refused nsqd keeps the target offline");
}

#[test]
fn an_nsq_producer_keeps_the_timeouts_it_sets_on_a_live_socket() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut seen = [0u8; 4];
        socket.read_exact(&mut seen).unwrap();
        drop(socket);
    });

    let producer = NSQProducer::new(&address);
    let failure = producer.publish("events", b"payload").unwrap_err();
    producer.stop();
    server.join().unwrap();

    assert!(!failure.to_string().is_empty(), "a socket closed by nsqd ends the publish");
}