use super::read_reply;
use std::io::{self, Cursor};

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
    assert!(error.to_string().contains("E_BAD_TOPIC"));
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
