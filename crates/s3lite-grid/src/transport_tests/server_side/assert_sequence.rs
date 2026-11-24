use crate::transport_tests::support::*;
use crate::internal::grid::*;
use std::time::Duration;
use tokio::sync::mpsc;
use crate::transport_tests::server_side::ends_connection::{assert_echo, assert_input_on_a_stream_that_takes_none_is_refused, assert_stream_acknowledges_answers_and_ends, register_counting_stream, register_echo};

// a ping with the wrong sequence number
async fn assert_ping_with_the_wrong_sequence_number_ends_the_mux(peer: &mut RawPeer) {
    peer.connect_mux(3, HANDLER_TEST2, b"hold").await;
    peer.next(|message| message.op == OP_ACK_MUX && message.mux_id == 3).await;
    peer.send(Message { op: OP_PING, mux_id: 3, seq: 9, payload: Some(PingMsg::default().marshal_msg(Vec::new()).unwrap()), ..Default::default() }).await;
    let pong = peer.next(|message| message.op == OP_PONG && message.mux_id == 3).await;
    let mut body = PongMsg::default();
    body.unmarshal_msg(pong.payload.as_deref().unwrap()).unwrap();
    assert!(body.err.unwrap().contains("sequence number mismatch"));
    peer.next(|message| message.op == OP_MUX_SERVER_MSG && message.mux_id == 3 && message.flags & FLAG_PAYLOAD_IS_ERR != Flags(0)).await;
}

// input with the wrong sequence number ends the mux like input at all
async fn assert_input_with_the_wrong_sequence_number_ends_the_mux(peer: &mut RawPeer) {
    peer.connect_mux(5, HANDLER_TEST2, b"hold").await;
    peer.next(|message| message.op == OP_ACK_MUX && message.mux_id == 5).await;
    peer.send(Message { op: OP_MUX_CLIENT_MSG, mux_id: 5, seq: 9, ..Default::default() }).await;
    peer.next(|message| message.op == OP_MUX_SERVER_MSG && message.mux_id == 5 && message.flags & FLAG_PAYLOAD_IS_ERR != Flags(0)).await;
}

// a ping in sequence keeps the stream alive
async fn assert_ping_in_sequence_keeps_the_stream_alive(peer: &mut RawPeer) {
    peer.connect_mux(4, HANDLER_TEST2, b"hold").await;
    peer.next(|message| message.op == OP_ACK_MUX && message.mux_id == 4).await;
    peer.send(Message { op: OP_PING, mux_id: 4, seq: 1, payload: Some(PingMsg::default().marshal_msg(Vec::new()).unwrap()), ..Default::default() }).await;
    let pong = peer.next(|message| message.op == OP_PONG && message.mux_id == 4).await;
    let mut body = PongMsg::default();
    body.unmarshal_msg(pong.payload.as_deref().unwrap()).unwrap();
    assert!(body.err.is_none() && !body.not_found);
}

// an unblock and a disconnect of the mux follow
async fn assert_unblock_out_of_sequence_ends_the_mux(peer: &mut RawPeer) {
    peer.send(Message { op: OP_UNBLOCK_SRV_MUX, mux_id: 4, seq: 2, ..Default::default() }).await;
    peer.send(Message { op: OP_UNBLOCK_SRV_MUX, mux_id: 4, seq: 7, ..Default::default() }).await;
    peer.next(|message| message.op == OP_MUX_SERVER_MSG && message.mux_id == 4 && message.flags & FLAG_PAYLOAD_IS_ERR != Flags(0)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stream_is_acknowledged_answers_and_ends_a_mux_that_sends_input_or_skips_a_sequence_number() {
    let (canceled_tx, mut canceled) = mpsc::unbounded_channel();
    let sut = ServerUnderTest::start().await;
    register_counting_stream(&sut.manager, canceled_tx);
    let mut peer = RawPeer::connect(&sut).await;

    assert_stream_acknowledges_answers_and_ends(&mut peer).await;
    assert_input_on_a_stream_that_takes_none_is_refused(&mut peer, &mut canceled).await;
    assert_ping_with_the_wrong_sequence_number_ends_the_mux(&mut peer).await;
    assert_input_with_the_wrong_sequence_number_ends_the_mux(&mut peer).await;
    assert_ping_in_sequence_keeps_the_stream_alive(&mut peer).await;
    assert_unblock_out_of_sequence_ends_the_mux(&mut peer).await;
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disconnecting_a_server_mux_cancels_its_handler() {
    let (canceled_tx, mut canceled) = mpsc::unbounded_channel();
    let sut = ServerUnderTest::start().await;
    register_counting_stream(&sut.manager, canceled_tx);
    let mut peer = RawPeer::connect(&sut).await;
    peer.connect_mux(1, HANDLER_TEST2, b"hold").await;
    peer.next(|message| message.op == OP_ACK_MUX).await;
    peer.send(Message { op: OP_DISCONNECT_SERVER_MUX, mux_id: 1, seq: 1, ..Default::default() }).await;
    tokio::time::timeout(Duration::from_secs(5), canceled.recv()).await.expect("the handler is canceled").unwrap();
    sut.stop();
}

async fn rejection_reason(stream: tokio::net::TcpStream) -> String {
    let mut peer = RawPeer::from_stream(stream);
    let answer = peer.next(|message| message.op == OP_CONNECT_RESPONSE).await;
    let mut response = ConnectResp::default();
    response.unmarshal_msg(answer.payload.as_deref().unwrap()).unwrap();
    assert!(!response.accepted);
    response.rejected_reason
}

// Sends `first_message` as the first websocket message of a fresh upgraded peer and expects a rejection naming `expected`.
async fn assert_first_message_is_rejected(sut: &ServerUnderTest, first_message: Vec<u8>, expected: &str) {
    let mut stream = RawPeer::upgraded(sut).await;
    crate::internal::grid::wsutil::write_message(&mut stream, ws::STATE_CLIENT_SIDE, ws::OP_BINARY, first_message).await.unwrap();
    assert!(rejection_reason(stream).await.contains(expected));
}

// a close frame instead of the connect: the peer is just dropped
async fn assert_close_frame_instead_of_connect_drops_the_peer(sut: &ServerUnderTest) {
    let mut stream = RawPeer::upgraded(sut).await;
    tokio::io::AsyncWriteExt::write_all(&mut stream, &client_frame(0x88, &[])).await.unwrap();
    assert!(RawPeer::from_stream(stream).closed_by_server().await);
}

// a peer that this node is the one to dial may not dial it
async fn assert_a_peer_that_this_node_dials_is_rejected() {
    let sut = ServerUnderTest::start_with_peer(true, |_| {}).await;
    let stream = RawPeer::upgraded(&sut).await;
    let mut peer = RawPeer::from_stream(stream);
    let request = ConnectReq { id: [1u8; 16], host: sut.peer.clone(), time: std::time::SystemTime::now(), token: "debug".into() };
    let wire = Message { op: OP_CONNECT, payload: Some(request.marshal_msg(Vec::new()).unwrap()), ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    peer.send_bytes(wire).await;
    let answer = peer.next(|message| message.op == OP_CONNECT_RESPONSE).await;
    let mut response = ConnectResp::default();
    response.unmarshal_msg(answer.payload.as_deref().unwrap()).unwrap();
    assert!(response.rejected_reason.contains("expected to be client side"), "{}", response.rejected_reason);
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connect_that_is_not_a_connect_is_rejected_with_the_reason() {
    let sut = ServerUnderTest::start().await;

    // the first message is not OpConnect
    let wire = Message { op: OP_PING, ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    assert_first_message_is_rejected(&sut, wire, "unexpected connect op").await;

    // the first message is no message
    assert_first_message_is_rejected(&sut, vec![0xc1, 0xc1], "error parsing grid connect").await;

    // the connect request is garbage
    let wire = Message { op: OP_CONNECT, payload: Some(vec![0xc1]), ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    assert_first_message_is_rejected(&sut, wire, "error parsing connectReq").await;

    assert_close_frame_instead_of_connect_drops_the_peer(&sut).await;
    sut.stop();

    assert_a_peer_that_this_node_dials_is_rejected().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_peer_that_connects_again_replaces_its_old_connection() {
    let sut = ServerUnderTest::start().await;
    register_echo(&sut.manager);
    let mut first = RawPeer::connect(&sut).await;
    assert_echo(&mut first, 1, b"one").await;
    let mut second = RawPeer::connect(&sut).await;
    assert_echo(&mut second, 1, b"two").await;
    assert!(first.closed_by_server().await);
    let stats = sut.connection().stats();
    assert!(stats.reconnect_count >= 1);
    assert_eq!(stats.connected, 1);
    assert!(stats.incoming_messages >= 2 && stats.outgoing_messages >= 2, "{stats:?}");
    assert_eq!(sut.connection().to_string(), format!("{}->{}", sut.connection().local, sut.peer));
    sut.stop();
}
