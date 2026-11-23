//! A raw websocket client against a real manager: what the server does with frames and messages it should not get.
use crate::support::{RawPeer, ServerUnderTest, client_frame, eventually, read_raw_frame};
use s3lite_grid::internal::grid::{
    ConnectReq, ConnectResp, FLAG_CR_CXXH3, FLAG_EOF, FLAG_PAYLOAD_IS_ERR, FLAG_STATELESS,
    FLAG_SUBROUTE, Flags, HandlerID, Manager, Message, MuxConnectError, OP_ACK_MUX, OP_CONNECT,
    OP_CONNECT_MUX, OP_CONNECT_RESPONSE, OP_DISCONNECT_CLIENT_MUX, OP_DISCONNECT_SERVER_MUX,
    OP_MERGED, OP_MUX_CLIENT_MSG, OP_MUX_CONNECT_ERROR, OP_MUX_SERVER_MSG, OP_PING, OP_PONG,
    OP_REQUEST, OP_RESPONSE, OP_UNBLOCK_SRV_MUX, Op, PingMsg, PongMsg, Receiver, STATE_CONNECTED,
    Sender, ws,
};
use s3lite_grid::internal::grid::handlers::{
    HANDLER_TEST, HANDLER_TEST2, RemoteErr, Requester, RoundTripper, StreamHandler,
    StreamHandlerFn, make_sub_handler_id,
};
use super::support::{manager, stream};
use base64::Engine as _;
use futures::future::BoxFuture;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

fn register_echo(manager: &Manager) {
    manager.register_single_handler(HANDLER_TEST, Arc::new(|payload: Vec<u8>| (Some(payload), None)), &[]).unwrap();
}

fn register_counting_stream(manager: &Manager, canceled: mpsc::UnboundedSender<()>) {
    let handle: StreamHandlerFn = Arc::new(move |ctx: s3lite_ctx::Ctx, payload: Vec<u8>, out: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        let canceled = canceled.clone();
        Box::pin(async move {
            if payload == b"hold" {
                ctx.cancelled().await;
                let _ = canceled.send(());
                return None;
            }
            let _ = out.send(payload).await;
            None
        })
    });
    manager.register_streaming_handler(HANDLER_TEST2, StreamHandler { handle, subroute: String::new(), out_capacity: 1 }).unwrap();
}

async fn assert_echo(peer: &mut RawPeer, mux_id: u64, payload: &[u8]) {
    peer.request(mux_id, HANDLER_TEST, payload).await;
    let response = peer.next(|message| message.op == OP_RESPONSE && message.mux_id == mux_id).await;
    assert_eq!(response.payload.as_deref(), Some(payload));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn garbage_after_the_connect_ends_the_connection_and_the_peer_may_come_back() {
    let sut = ServerUnderTest::start().await;
    register_echo(&sut.manager);
    let mut peer = RawPeer::connect(&sut).await;
    assert!(peer.response.accepted);
    assert_eq!(sut.connection().state(), STATE_CONNECTED);
    peer.send_bytes(vec![0xc1, 0xff, 0x00]).await;
    assert!(peer.closed_by_server().await);
    eventually("connection leaves the connected state", || sut.connection().state() != STATE_CONNECTED).await;

    let mut again = RawPeer::connect(&sut).await;
    assert_echo(&mut again, 1, b"back").await;
    assert!(sut.connection().stats().reconnect_count >= 1);
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_with_a_wrong_checksum_is_refused() {
    let sut = ServerUnderTest::start().await;
    register_echo(&sut.manager);
    let mut peer = RawPeer::connect(&sut).await;
    let mut wire = Message { op: OP_REQUEST, mux_id: 1, handler: HANDLER_TEST, flags: FLAG_EOF | FLAG_CR_CXXH3, payload: Some(b"x".to_vec()), ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    wire.extend_from_slice(&[1, 2, 3, 4]);
    peer.send_bytes(wire).await;
    assert!(peer.closed_by_server().await);
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_correct_checksum_and_a_subroute_are_accepted() {
    let sut = ServerUnderTest::start().await;
    sut.manager.register_single_handler(HANDLER_TEST, Arc::new(|payload: Vec<u8>| (Some([b"sub:".to_vec(), payload].concat()), None)), &["drive1"]).unwrap();
    let mut peer = RawPeer::connect(&sut).await;
    let message = Message { op: OP_REQUEST, mux_id: 1, handler: HANDLER_TEST, flags: FLAG_EOF | FLAG_CR_CXXH3 | FLAG_SUBROUTE, payload: Some(b"x".to_vec()), ..Default::default() };
    let mut wire = message.marshal_msg(Vec::new()).unwrap();
    wire.extend_from_slice(&make_sub_handler_id(HANDLER_TEST, "drive1").0);
    let hash = xxhash_rust::xxh3::xxh3_64(&wire) as u32;
    wire.extend_from_slice(&hash.to_le_bytes());
    peer.send_bytes(wire).await;
    let response = peer.next(|message| message.op == OP_RESPONSE).await;
    assert_eq!(response.payload.as_deref(), Some(&b"sub:x"[..]));

    // the same request without the subroute names a handler nobody registered
    peer.request(2, HANDLER_TEST, b"y").await;
    let refused = peer.next(|message| message.op == OP_MUX_CONNECT_ERROR && message.mux_id == 2).await;
    let mut error = MuxConnectError::default();
    error.unmarshal_msg(refused.payload.as_deref().unwrap()).unwrap();
    assert!(error.error.contains("Invalid Handler"), "{}", error.error);
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_truncated_merged_message_ends_the_connection() {
    let sut = ServerUnderTest::start().await;
    register_echo(&sut.manager);
    let mut peer = RawPeer::connect(&sut).await;
    let message = Message { op: OP_REQUEST, mux_id: 1, handler: HANDLER_TEST, flags: FLAG_EOF, payload: Some(b"x".to_vec()), ..Default::default() };
    let mut wire = RawPeer::merged(&[message.clone(), message]);
    wire.truncate(wire.len() - 4);
    peer.send_bytes(wire).await;
    assert!(peer.closed_by_server().await);

    // an inner message that is no message at all
    let mut peer = RawPeer::connect(&sut).await;
    let mut wire = Message { op: OP_MERGED, seq: 1, ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    wire = s3lite_msgp::append_bytes(wire, &[0xc1, 0xc1]);
    peer.send_bytes(wire).await;
    assert!(peer.closed_by_server().await);
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn merged_requests_are_answered_one_by_one() {
    let sut = ServerUnderTest::start().await;
    register_echo(&sut.manager);
    let mut peer = RawPeer::connect(&sut).await;
    let one = Message { op: OP_REQUEST, mux_id: 1, handler: HANDLER_TEST, flags: FLAG_EOF, payload: Some(b"one".to_vec()), ..Default::default() };
    let two = Message { op: OP_REQUEST, mux_id: 2, handler: HANDLER_TEST, flags: FLAG_EOF, payload: Some(b"two".to_vec()), ..Default::default() };
    peer.send_bytes(RawPeer::merged(&[one, two])).await;
    let first = peer.next(|message| message.op == OP_RESPONSE && message.mux_id == 1).await;
    let second = peer.next(|message| message.op == OP_RESPONSE && message.mux_id == 2).await;
    assert_eq!((first.payload.as_deref(), second.payload.as_deref()), (Some(&b"one"[..]), Some(&b"two"[..])));
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_in_fragments_with_a_ping_in_between_is_one_message() {
    let sut = ServerUnderTest::start().await;
    register_echo(&sut.manager);
    let mut peer = RawPeer::connect(&sut).await;
    let wire = Message { op: OP_REQUEST, mux_id: 1, handler: HANDLER_TEST, flags: FLAG_EOF, payload: Some(b"in three parts".to_vec()), ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    let (test_first, rest) = wire.split_at(5);
    let (second, value) = rest.split_at(6);
    peer.send_raw(&client_frame(0x02, test_first)).await; // binary, not final
    peer.send_raw(&client_frame(0x09, b"are you there")).await; // ping between fragments
    peer.send_raw(&client_frame(0x00, second)).await; // continuation
    peer.send_raw(&client_frame(0x80, value)).await; // final continuation
    // a pong comes back before the answer
    let (first, payload) = read_raw_frame(&mut peer.stream).await;
    assert_eq!((first, payload.as_slice()), (0x8a, &b"are you there"[..]));
    let response = peer.next(|message| message.op == OP_RESPONSE).await;
    assert_eq!(response.payload.as_deref(), Some(&b"in three parts"[..]));
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn text_frames_are_skipped_and_a_ping_between_frames_is_answered() {
    let sut = ServerUnderTest::start().await;
    register_echo(&sut.manager);
    let mut peer = RawPeer::connect(&sut).await;
    peer.send_raw(&client_frame(0x81, b"this is text")).await;
    peer.send_raw(&client_frame(0x89, b"ping")).await;
    peer.send_raw(&client_frame(0x8a, b"unsolicited pong")).await;
    let (first, payload) = read_raw_frame(&mut peer.stream).await;
    assert_eq!((first, payload.as_slice()), (0x8a, &b"ping"[..]));
    assert_echo(&mut peer, 1, b"still serving").await;
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_close_frame_is_echoed_and_ends_the_connection() {
    let sut = ServerUnderTest::start().await;
    let mut peer = RawPeer::connect(&sut).await;
    let mut payload = 1000u16.to_be_bytes().to_vec();
    payload.extend_from_slice(b"bye");
    peer.send_raw(&client_frame(0x88, &payload)).await;
    let (first, echoed) = read_raw_frame(&mut peer.stream).await;
    assert_eq!((first, echoed), (0x88, payload));
    assert!(peer.closed_by_server().await);
    eventually("connection leaves the connected state", || sut.connection().state() != STATE_CONNECTED).await;
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_frame_header_that_lies_ends_the_connection() {
    let sut = ServerUnderTest::start().await;
    let mut peer = RawPeer::connect(&sut).await;
    // a control frame of 126 bytes (RFC 6455 limits them to 125)
    peer.send_raw(&client_frame(0x89, &[0u8; 126])).await;
    assert!(peer.closed_by_server().await);
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unknown_operations_and_unknown_muxes_are_answered_and_the_connection_survives() {
    let sut = ServerUnderTest::start().await;
    register_echo(&sut.manager);
    let mut peer = RawPeer::connect(&sut).await;
    peer.send(Message { op: Op(200), mux_id: 5, ..Default::default() }).await;
    // a pong for a mux that does not exist: the server tells the peer to drop it
    peer.send(Message { op: OP_PONG, mux_id: 77, payload: Some(PongMsg::default().marshal_msg(Vec::new()).unwrap()), ..Default::default() }).await;
    let dropped = peer.next(|message| message.op == OP_DISCONNECT_CLIENT_MUX).await;
    assert_eq!(dropped.mux_id, 77);
    // a ping for a mux that does not exist is answered "not found"
    peer.send(Message { op: OP_PING, mux_id: 78, payload: Some(PingMsg::default().marshal_msg(Vec::new()).unwrap()), ..Default::default() }).await;
    let pong = peer.next(|message| message.op == OP_PONG && message.mux_id == 78).await;
    let mut body = PongMsg::default();
    body.unmarshal_msg(pong.payload.as_deref().unwrap()).unwrap();
    assert!(body.not_found);
    // a ping whose payload is not a ping is logged and still answered
    peer.send(Message { op: OP_PING, mux_id: 0, payload: Some(vec![0xc1]), ..Default::default() }).await;
    peer.next(|message| message.op == OP_PONG && message.mux_id == 0).await;
    // unblocks, disconnects and client messages for muxes that are gone are ignored or answered
    peer.send(Message { op: OP_UNBLOCK_SRV_MUX, mux_id: 79, payload: Some(vec![1, 2]), ..Default::default() }).await;
    peer.send(Message { op: OP_DISCONNECT_SERVER_MUX, mux_id: 80, payload: Some(vec![1, 2]), ..Default::default() }).await;
    peer.send(Message { op: OP_DISCONNECT_CLIENT_MUX, mux_id: 81, payload: Some(vec![1, 2]), ..Default::default() }).await;
    peer.send(Message { op: OP_MUX_SERVER_MSG, mux_id: 82, payload: Some(vec![1, 2]), ..Default::default() }).await;
    peer.send(Message { op: OP_RESPONSE, mux_id: 83, payload: Some(vec![1, 2]), ..Default::default() }).await;
    peer.send(Message { op: OP_ACK_MUX, mux_id: 84, payload: Some(vec![1, 2]), ..Default::default() }).await;
    peer.send(Message { op: OP_MUX_CONNECT_ERROR, mux_id: 85, payload: Some(vec![1, 2]), ..Default::default() }).await;
    peer.send(Message { op: OP_MUX_CLIENT_MSG, mux_id: 86, payload: Some(vec![1, 2]), ..Default::default() }).await;
    assert_eq!(peer.next(|message| message.op == OP_DISCONNECT_CLIENT_MUX && message.mux_id == 82).await.mux_id, 82);
    assert_eq!(peer.next(|message| message.op == OP_DISCONNECT_CLIENT_MUX && message.mux_id == 84).await.mux_id, 84);
    assert_eq!(peer.next(|message| message.op == OP_DISCONNECT_CLIENT_MUX && message.mux_id == 86).await.mux_id, 86);
    assert_echo(&mut peer, 1, b"fine").await;
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn requests_and_streams_to_handlers_that_do_not_exist_are_refused_with_a_reason() {
    let sut = ServerUnderTest::start().await;
    let mut peer = RawPeer::connect(&sut).await;
    let refused = |text: &'static str, message: Message| async move { (text, message) };
    let cases = vec![
        refused("Invalid Handler", Message { op: OP_REQUEST, mux_id: 1, handler: HandlerID(250), flags: FLAG_EOF, payload: Some(vec![]), ..Default::default() }).await,
        refused("Invalid Handler", Message { op: OP_REQUEST, mux_id: 2, handler: HANDLER_TEST, flags: FLAG_EOF, payload: Some(vec![]), ..Default::default() }).await,
        refused("Stateless streams not supported", Message { op: OP_CONNECT_MUX, mux_id: 3, handler: HANDLER_TEST2, flags: FLAG_STATELESS, payload: Some(vec![]), ..Default::default() }).await,
        refused("Invalid Handler", Message { op: OP_CONNECT_MUX, mux_id: 4, handler: HandlerID(250), payload: Some(vec![]), ..Default::default() }).await,
        refused("Invalid Handler", Message { op: OP_CONNECT_MUX, mux_id: 5, handler: HANDLER_TEST2, payload: Some(vec![]), ..Default::default() }).await,
    ];
    for (text, message) in cases {
        let mux_id = message.mux_id;
        peer.send(message).await;
        let answer = peer.next(|answer| answer.op == OP_MUX_CONNECT_ERROR && answer.mux_id == mux_id).await;
        let mut error = MuxConnectError::default();
        error.unmarshal_msg(answer.payload.as_deref().unwrap()).unwrap();
        assert!(error.error.contains(text), "mux {mux_id}: {}", error.error);
    }
    sut.stop();
}

// the stream: acknowledge, one response, end of stream
async fn assert_stream_acknowledges_answers_and_ends(peer: &mut RawPeer) {
    peer.connect_mux(1, HANDLER_TEST2, b"hello").await;
    peer.next(|message| message.op == OP_ACK_MUX && message.mux_id == 1).await;
    let answer = peer.next(|message| message.op == OP_MUX_SERVER_MSG && message.mux_id == 1 && message.payload.is_some()).await;
    assert_eq!(answer.payload.as_deref(), Some(&b"hello"[..]));
    // the server may send one message per token: the end of the stream waits until the peer has taken the answer
    peer.send(Message { op: OP_UNBLOCK_SRV_MUX, mux_id: 1, seq: 1, ..Default::default() }).await;
    let end = peer.next(|message| message.op == OP_MUX_SERVER_MSG && message.mux_id == 1 && message.flags & FLAG_EOF != Flags(0)).await;
    assert_eq!(end.flags & FLAG_PAYLOAD_IS_ERR, Flags(0));
}

// input on a stream that takes none
async fn assert_input_on_a_stream_that_takes_none_is_refused(peer: &mut RawPeer, canceled: &mut mpsc::UnboundedReceiver<()>) {
    peer.connect_mux(2, HANDLER_TEST2, b"hold").await;
    peer.next(|message| message.op == OP_ACK_MUX && message.mux_id == 2).await;
    peer.send(Message { op: OP_MUX_CLIENT_MSG, mux_id: 2, seq: 1, payload: Some(b"input".to_vec()), ..Default::default() }).await;
    let refusal = peer.next(|message| message.op == OP_MUX_SERVER_MSG && message.mux_id == 2 && message.flags & FLAG_PAYLOAD_IS_ERR != Flags(0)).await;
    assert_eq!(refusal.payload.as_deref(), Some(&b"did not expect inbound message"[..]));
    tokio::time::timeout(Duration::from_secs(5), canceled.recv()).await.expect("the handler is canceled").unwrap();
}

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
    s3lite_grid::internal::grid::wsutil::write_message(&mut stream, ws::STATE_CLIENT_SIDE, ws::OP_BINARY, first_message).await.unwrap();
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
