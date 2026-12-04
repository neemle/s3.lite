use super::{publish_message, read_reply};
use std::io::{self, Cursor, Read, Write};

fn frame(frame_type: u32, body: &[u8]) -> Vec<u8> {
    let size = u32::try_from(4 + body.len()).unwrap();
    let mut bytes = size.to_be_bytes().to_vec();
    bytes.extend_from_slice(&frame_type.to_be_bytes());
    bytes.extend_from_slice(body);
    bytes
}

#[test]
fn nsq_response_reader_distinguishes_a_pub_acknowledgement_from_a_server_error() {
    read_reply(&mut Cursor::new(frame(0, b"OK"))).unwrap().unwrap();

    let error = read_reply(&mut Cursor::new(frame(1, b"E_BAD_TOPIC")))
        .unwrap()
        .unwrap_err();
    assert_eq!(error.to_string(), "E_BAD_TOPIC");
}

#[test]
fn an_nsq_connection_eof_is_an_io_error() {
    let empty = read_reply(&mut Cursor::new(Vec::<u8>::new())).unwrap_err();
    assert_eq!(empty.kind(), io::ErrorKind::UnexpectedEof);

    let mut missing_payload = frame(0, b"OK");
    missing_payload.pop();
    let error = read_reply(&mut Cursor::new(missing_payload)).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
}

#[test]
fn nsq_reply_rejects_a_frame_size_smaller_than_the_type_field() {
    let mut input = Cursor::new(3u32.to_be_bytes().to_vec());
    let error = read_reply(&mut input).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
}

#[test]
fn nsq_rejects_an_oversized_reply_before_reading_its_frame_type() {
    let length = u32::try_from(super::MAX_RESPONSE_FRAME + 1).unwrap();
    let mut reported = Cursor::new(length.to_be_bytes());

    let error = read_reply(&mut reported).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(error.to_string().contains("response frame too large"));
    assert_eq!(reported.position(), 4);
}

struct Exchange {
    incoming: Cursor<Vec<u8>>,
    outgoing: Vec<u8>,
    // Set when the peer is expected to break the write of the frame instead of answering it.
    refuse_write: bool,
}

impl Read for Exchange {
    fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
        self.incoming.read(data)
    }
}

impl Write for Exchange {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.refuse_write {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.outgoing.write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn nsq_publish_writes_the_topic_and_length_prefixed_notification_before_reading_the_ack() {
    let notification = br#"{"Records":[{"eventName":"s3:ObjectCreated:Put"}]}"#;
    let mut exchange = Exchange {
        incoming: Cursor::new(frame(0, b"OK")),
        outgoing: Vec::new(),
        refuse_write: false,
    };

    publish_message(&mut exchange, "objects-created", notification).unwrap().unwrap();

    let body_length = u32::try_from(notification.len()).unwrap();
    let expected = [b"PUB objects-created\n".as_slice(), &body_length.to_be_bytes(), notification].concat();
    assert_eq!(exchange.outgoing, expected);
}

#[test]
fn an_nsq_heartbeat_does_not_acknowledge_the_pending_publish() {
    let mut exchange = Exchange {
        incoming: Cursor::new([frame(0, b"_heartbeat_"), frame(1, b"E_PUB_FAILED")].concat()),
        outgoing: Vec::new(),
        refuse_write: false,
    };

    let error = read_reply(&mut exchange).unwrap().unwrap_err();

    assert!(error.to_string().contains("E_PUB_FAILED"));
    assert_eq!(exchange.outgoing, b"NOP\n");
}

// The frame of a PUB is written before any answer is read: a peer that breaks the write never gets as far as
// the reply reader, and the failure of the write is what the caller learns.
#[test]
fn an_nsq_publish_the_connection_breaks_on_write_never_reads_a_reply() {
    let mut exchange = Exchange {
        incoming: Cursor::new(frame(0, b"OK")),
        outgoing: Vec::new(),
        refuse_write: true,
    };

    let failure = publish_message(&mut exchange, "objects-created", b"payload").unwrap_err();

    assert_eq!(failure.kind(), io::ErrorKind::BrokenPipe);
    assert!(exchange.outgoing.is_empty(), "nothing of the frame reached the peer");
}

// The answer to a heartbeat is written before the next frame is read: a connection that cannot take that
// answer ends the exchange with the failure of the write, and no reply is ever asked for.
#[test]
fn an_nsq_heartbeat_the_connection_cannot_answer_ends_the_exchange() {
    let mut exchange = Exchange {
        incoming: Cursor::new(frame(0, b"_heartbeat_")),
        outgoing: Vec::new(),
        refuse_write: true,
    };

    let failure = read_reply(&mut exchange).unwrap_err();

    assert_eq!(failure.kind(), io::ErrorKind::BrokenPipe);
    assert!(exchange.outgoing.is_empty(), "nothing of the answer reached the peer");
}
