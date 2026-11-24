use super::*;
use crate::internal::grid::msg::OP_PING;

// A message is the sender of its own frame: the size and the operation come from the message itself.
#[test]
fn a_message_announces_its_own_size_and_operation() {
    let message = Message { op: OP_PING, payload: Some(vec![1, 2, 3]), ..Default::default() };
    assert_eq!(Sender::msgsize(&message), message.msgsize());
    assert_eq!(Sender::op(&message), OP_PING);
}
