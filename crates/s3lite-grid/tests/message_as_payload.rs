//! A `Message` can itself be the payload of a grid call: it is encoded by its own codec.
use s3lite_grid::internal::grid::{Message, Sender, OP_PING};

#[test]
fn a_message_sent_as_a_payload_uses_its_own_codec() {
    let message = Message { op: OP_PING, seq: 3, payload: Some(b"body".to_vec()), ..Default::default() };
    let payload: &dyn Sender = &message;
    let wire = payload.marshal_msg(Vec::new()).unwrap();
    assert_eq!(wire, message.marshal_msg(Vec::new()).unwrap());
    assert!(wire.len() <= payload.msgsize(), "the size is an upper bound for the encoding");
    assert_eq!(payload.op(), OP_PING);
}
