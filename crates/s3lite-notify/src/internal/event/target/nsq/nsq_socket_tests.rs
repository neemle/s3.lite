use super::NSQProducer;
use super::super::nsq_functions::new_nsq_target;
use super::super::nsq_transport::make_producer;
use crate::internal::event::target::nsq::{NSQArgs, MAX_RESPONSE_FRAME};
use crate::internal::store;
use crate::pkg::net::parse_host;
use std::io::{self, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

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

// The reply reader is generic over the stream, so the shapes of an answer are proven twice: over an in-memory
// buffer in nsq_reply_tests, and here over the socket type the producer really keeps. A live nsqd sends a
// heartbeat frame while the server is busy: the protocol answers it with NOP and keeps waiting for the real
// answer to the PUB. The error frame that follows is an answer, not a lost connection, so the producer keeps
// the socket for the next publish.
#[test]
fn a_real_nsqd_heartbeat_is_answered_with_nop_before_the_publish_result() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut handshake = [0u8; 4];
        socket.read_exact(&mut handshake).unwrap();
        let mut published = [0u8; PUBLISH.len()];
        socket.read_exact(&mut published).unwrap();
        socket.write_all(&frame(0, b"_heartbeat_")).unwrap();
        socket.write_all(&frame(1, b"E_PUB_FAILED")).unwrap();
        socket.flush().unwrap();
        let mut answer = [0u8; 4];
        socket.read_exact(&mut answer).unwrap();
        (handshake.to_vec(), published.to_vec(), answer.to_vec())
    });

    let producer = NSQProducer::new(&address);
    let failure = producer.publish("events", b"payload").unwrap_err();
    assert!(producer.conn.lock().unwrap().is_some(), "an answer of the server keeps the connection open");
    producer.stop();
    let (handshake, published, answer) = server.join().unwrap();

    assert_eq!(handshake, b"  V2");
    assert_eq!(published, PUBLISH);
    assert_eq!(answer, b"NOP\n", "the heartbeat is answered before the next frame is read");
    assert_eq!(failure.to_string(), "E_PUB_FAILED");
}

// The frame size is the claim of the server: a size below the four bytes of the frame type cannot be read, and
// the reader says so instead of waiting for bytes that never come.
#[test]
fn a_real_nsqd_that_claims_a_frame_smaller_than_its_type_field_is_refused() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket.read_exact(&mut [0u8; 4]).unwrap();
        socket.read_exact(&mut [0u8; PUBLISH.len()]).unwrap();
        socket.write_all(&3u32.to_be_bytes()).unwrap();
        socket.flush().unwrap();
    });

    let producer = NSQProducer::new(&address);
    let failure = producer.publish("events", b"payload").unwrap_err();

    let error = failure.downcast_ref::<io::Error>().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(error.to_string().contains("response frame too small"), "{error}");
    assert!(producer.conn.lock().unwrap().is_none(), "a broken exchange ends the connection");
    server.join().unwrap();
}

// A size above the cap of the crate is refused before any byte of the frame is taken, so a hostile or broken
// server cannot make the producer allocate the frame it claims.
#[test]
fn a_real_nsqd_that_claims_an_oversized_frame_is_refused_before_its_bytes_are_read() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket.read_exact(&mut [0u8; 4]).unwrap();
        socket.read_exact(&mut [0u8; PUBLISH.len()]).unwrap();
        let claimed = u32::try_from(MAX_RESPONSE_FRAME + 1).unwrap();
        socket.write_all(&claimed.to_be_bytes()).unwrap();
        socket.flush().unwrap();
    });

    let producer = NSQProducer::new(&address);
    let failure = producer.publish("events", b"payload").unwrap_err();

    let error = failure.downcast_ref::<io::Error>().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(error.to_string().contains("response frame too large"), "{error}");
    server.join().unwrap();
}

// A server that hangs up inside the frame type: the reader asked for four bytes and the socket delivered none of
// the remaining ones, which is an end of the exchange and not an answer.
#[test]
fn a_real_nsqd_that_hangs_up_inside_the_frame_type_ends_the_publish() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket.read_exact(&mut [0u8; 4]).unwrap();
        socket.read_exact(&mut [0u8; PUBLISH.len()]).unwrap();
        socket.write_all(&100u32.to_be_bytes()).unwrap();
        socket.write_all(&[0, 0]).unwrap();
        socket.flush().unwrap();
    });

    let producer = NSQProducer::new(&address);
    let failure = producer.publish("events", b"payload").unwrap_err();

    assert_eq!(failure.downcast_ref::<io::Error>().unwrap().kind(), io::ErrorKind::UnexpectedEof);
    server.join().unwrap();
}

// The same for the payload of the frame: the bounded reader stops as soon as the socket stops answering, and it
// never waits for the whole claimed size.
#[test]
fn a_real_nsqd_that_hangs_up_inside_the_frame_payload_ends_the_publish() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket.read_exact(&mut [0u8; 4]).unwrap();
        socket.read_exact(&mut [0u8; PUBLISH.len()]).unwrap();
        socket.write_all(&100u32.to_be_bytes()).unwrap();
        socket.write_all(&0u32.to_be_bytes()).unwrap();
        socket.write_all(b"OK").unwrap();
        socket.flush().unwrap();
    });

    let producer = NSQProducer::new(&address);
    let failure = producer.publish("events", b"payload").unwrap_err();

    assert_eq!(failure.downcast_ref::<io::Error>().unwrap().kind(), io::ErrorKind::UnexpectedEof);
    server.join().unwrap();
}

// The PUB frame is written before the answer is read. A server that accepts the connection and then stops
// reading fills the send buffer of the socket, so the write of the frame is what fails - after the timeout the
// producer sets on its own socket - and no reply is ever asked for.
#[test]
fn a_real_nsqd_that_stops_reading_breaks_the_publish_while_the_frame_is_written() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let server = thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        thread::sleep(Duration::from_secs(5));
        drop(socket);
    });

    let producer = NSQProducer::new(&address);
    let failure = producer.publish("events", &vec![b'x'; 4 << 20]).unwrap_err();

    assert_eq!(failure.downcast_ref::<io::Error>().unwrap().kind(), io::ErrorKind::WouldBlock, "the write of the frame timed out");
    assert!(producer.conn.lock().unwrap().is_none(), "a connection that broke while writing is dropped");
    producer.stop();
    server.join().unwrap();
}