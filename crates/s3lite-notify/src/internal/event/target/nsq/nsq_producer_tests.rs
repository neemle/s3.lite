use super::NSQProducer;
use super::super::nsq_transport::{NsqClient, make_producer};
use std::collections::VecDeque;
use std::io::{self, Cursor, Read, Write};
use std::sync::Mutex;

const ADDRESS: &str = "nsq.example:4150";

#[derive(Default)]
struct Connection {
    replies: Cursor<Vec<u8>>,
    sent: Vec<u8>,
    writes: usize,
    disconnect_on_write: Option<usize>,
}

impl Read for Connection {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.replies.read(output)
    }
}

impl Write for Connection {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.writes += 1;
        if self.disconnect_on_write == Some(self.writes) {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.sent.write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn producer(connections: impl IntoIterator<Item = io::Result<Connection>>) -> NSQProducer<Connection> {
    let connections = Mutex::new(connections.into_iter().collect::<VecDeque<_>>());
    NSQProducer::with_dial(ADDRESS, move |address| {
        assert_eq!(address, ADDRESS);
        Ok(connections.lock().unwrap().pop_front().expect("unexpected additional dial")?)
    })
}

#[test]
fn nsq_reuses_a_connection_after_a_server_rejects_one_publish() {
    let producer = producer([Ok(Connection {
        replies: Cursor::new(b"\0\0\0\x0f\0\0\0\x01E_BAD_TOPIC\0\0\0\x06\0\0\0\0OK".to_vec()),
        ..Default::default()
    })]);

    let client: &dyn NsqClient = &producer;
    client.ping().unwrap();
    assert_eq!(client.publish("bad*topic", b"object").unwrap_err().to_string(), "E_BAD_TOPIC");
    client.publish("objects", b"object").unwrap();

    let slot = producer.conn.lock().unwrap();
    assert_eq!(
        slot.as_ref().unwrap().sent,
        b"  V2NOP\nPUB bad*topic\n\0\0\0\x06objectPUB objects\n\0\0\0\x06object"
    );
}

#[test]
fn a_native_nsq_producer_is_disconnected_until_the_first_command() {
    let producer = NSQProducer::new(ADDRESS);

    assert_eq!(producer.addr, ADDRESS);
    assert!(producer.conn.lock().unwrap().is_none());
}

#[test]
fn a_stopped_nsq_producer_never_reopens_the_connection() {
    let producer = producer([
        Ok(Connection::default()),
        Ok(Connection {
            replies: Cursor::new(b"\0\0\0\x06\0\0\0\0OK".to_vec()),
            ..Default::default()
        }),
    ]);
    let client: &dyn NsqClient = &producer;
    client.ping().unwrap();
    client.stop();
    assert!(producer.conn.lock().unwrap().is_none());

    let failure = client.publish("objects", b"object").unwrap_err();
    assert_eq!(failure.downcast_ref(), Some(&crate::internal::store::StoreError::NotConnected));
    let failure = client.ping().unwrap_err();
    assert_eq!(failure.downcast_ref(), Some(&crate::internal::store::StoreError::NotConnected));
    assert!(producer.conn.lock().unwrap().is_none());
}

#[test]
fn nsq_drops_a_disconnected_publisher_and_reconnects_on_the_next_send() {
    let producer = producer([
        Ok(Connection::default()),
        Ok(Connection {
            replies: Cursor::new(b"\0\0\0\x06\0\0\0\0OK".to_vec()),
            ..Default::default()
        }),
    ]);

    let failure = producer.publish("objects", b"object").unwrap_err();
    assert_eq!(failure.downcast_ref::<io::Error>().unwrap().kind(), io::ErrorKind::UnexpectedEof);
    assert!(producer.conn.lock().unwrap().is_none());

    producer.publish("objects", b"object").unwrap();
    assert_eq!(producer.conn.lock().unwrap().as_ref().unwrap().sent, b"  V2PUB objects\n\0\0\0\x06object");
}

#[test]
fn nsq_retries_after_a_refused_connection_or_a_broken_handshake_or_ping() {
    let producer = producer([
        Err(io::ErrorKind::ConnectionRefused.into()),
        Ok(Connection { disconnect_on_write: Some(1), ..Default::default() }),
        Ok(Connection { disconnect_on_write: Some(2), ..Default::default() }),
        Ok(Connection::default()),
    ]);

    for expected in [io::ErrorKind::ConnectionRefused, io::ErrorKind::BrokenPipe, io::ErrorKind::BrokenPipe] {
        let failure = producer.ping().unwrap_err();
        assert_eq!(failure.downcast_ref::<io::Error>().unwrap().kind(), expected);
        assert!(producer.conn.lock().unwrap().is_none());
    }

    producer.ping().unwrap();
    assert_eq!(producer.conn.lock().unwrap().as_ref().unwrap().sent, b"  V2NOP\n");
}

#[test]
fn the_nsq_factory_makes_a_producer_that_dials_only_when_the_first_command_is_sent() {
    let producer = make_producer("127.0.0.1:1");

    let error = producer.publish("events", b"{}").err().unwrap();

    assert!(error.downcast_ref::<io::Error>().is_some(), "expected the deferred dial to fail with a socket error, got {error}");
}

// The same broken write through the producer: the handshake reached the peer, the PUB frame did not, and the
// connection is dropped so the next command dials a fresh one.
#[test]
fn an_nsq_producer_that_breaks_while_writing_a_publish_drops_the_connection() {
    let producer = producer([Ok(Connection { disconnect_on_write: Some(2), ..Default::default() })]);

    let failure = producer.publish("objects", b"object").unwrap_err();

    assert_eq!(failure.downcast_ref::<io::Error>().unwrap().kind(), io::ErrorKind::BrokenPipe);
    assert!(producer.conn.lock().unwrap().is_none(), "the broken connection is not kept for the next publish");
}
