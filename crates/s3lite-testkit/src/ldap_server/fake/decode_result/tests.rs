use super::*;
use crate::ldap_server::ber::{oct, seq, tlv};

// The pieces of the fake server that the directory tests reach only through the wire.
#[test]
fn the_decoder_keeps_the_operations_it_does_not_know_and_a_page_of_size_zero_is_everything() {
    // an abandon request (tag 0x50): the server only notes that it came
    let frame = seq(&[int(0x02, 7), tlv(0x50, &[])]);
    let request = decode_req(&frame);
    assert_eq!((request.id, matches!(request.op, Op::Other(0x50))), (7, true));

    let first = Entry::new("cn=a", &[]);
    let second = Entry::new("cn=b", &[]);
    let value = seq(&[int(0x02, 0), oct(0x04, b"")]);
    let (page, _) = paged(&[&first, &second], &value);
    assert_eq!(page.len(), 2);
}

#[test]
fn an_action_without_a_stream_ends_the_connection() {
    let mut stream = None;
    assert!(!perform(&mut stream, Out::Frame(vec![1])));
    assert!(!perform(&mut stream, Out::StartTls));
    assert!(perform(&mut stream, Out::Sleep(std::time::Duration::ZERO)));
    assert!(!perform(&mut stream, Out::Close));
}
