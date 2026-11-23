use s3lite_grid::internal::grid::*;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use crate::single_stream::echo;
use crate::ping_connect::{assert_connect_accepted, assert_upgrade_head, decode_connect_response, send_frame, websocket_handshake};
use crate::peer_fixture::PeerFixture;

// connection level ping (mux 0): the pong echoes pingMsg.T
async fn assert_ping_pong(tcp_stream: &mut tokio::net::TcpStream) {
    let ping_time = std::time::SystemTime::now();
    let ping = PingMsg { time: ping_time }.marshal_msg(Vec::new()).unwrap();
    let frame = Message { op: OP_PING, deadline_ms: 10000, payload: Some(ping), ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    send_frame(tcp_stream, frame).await;
    let pong = next_message(tcp_stream, |message| message.op == OP_PONG).await;
    let mut pong_msg = PongMsg::default();
    pong_msg.unmarshal_msg(pong.payload.as_deref().unwrap()).unwrap();
    assert_eq!(pong.mux_id, 0);
    assert!(!pong_msg.not_found);
    assert_eq!(pong_msg.time, ping_time);
}

// single request on mux 1 to the echo handler: OpRequest -> OpResponse with the same mux id and FlagEOF
async fn assert_echo_request(tcp_stream: &mut tokio::net::TcpStream) {
    let request = Message { op: OP_REQUEST, mux_id: 1, seq: 0, handler: HANDLER_TEST, flags: FLAG_EOF, deadline_ms: 5000, payload: Some(b"derived".to_vec()), ..Default::default() };
    send_frame(tcp_stream, request.marshal_msg(Vec::new()).unwrap()).await;
    let response = next_message(tcp_stream, |message| message.op == OP_RESPONSE).await;
    assert_eq!(response.mux_id, 1);
    assert!(response.flags & FLAG_EOF != Flags(0));
    assert_eq!(response.payload.as_deref(), Some(&b"derived"[..]));
}

// unknown handler on mux 2: OpMuxConnectError with the message
async fn assert_unknown_handler(tcp_stream: &mut tokio::net::TcpStream) {
    let request = Message { op: OP_REQUEST, mux_id: 2, handler: HandlerID(HANDLER_TEST.0 - 1), flags: FLAG_EOF, payload: Some(vec![]), ..Default::default() };
    send_frame(tcp_stream, request.marshal_msg(Vec::new()).unwrap()).await;
    let error_message = next_message(tcp_stream, |message| message.op == OP_MUX_CONNECT_ERROR).await;
    assert_eq!(error_message.mux_id, 2);
    let mut connect_error = MuxConnectError::default();
    connect_error.unmarshal_msg(error_message.payload.as_deref().unwrap()).unwrap();
    assert!(connect_error.error.contains("Invalid Handler"), "{}", connect_error.error);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hand_written_client_connects_requests_and_pings() {
    let fixture = PeerFixture::start();
    fixture.manager.register_single_handler(HANDLER_TEST, echo(), &[]).unwrap();
    let (mut tcp_stream, head) = websocket_handshake(&fixture.address).await;
    assert_upgrade_head(&String::from_utf8(head).unwrap());
    assert_connect_accepted(&mut tcp_stream, &fixture).await;
    assert_ping_pong(&mut tcp_stream).await;
    assert_echo_request(&mut tcp_stream).await;
    assert_unknown_handler(&mut tcp_stream).await;

    // the manager side reports the connection as up
    let connection = fixture.manager.connection(&fixture.peer).unwrap();
    assert_eq!(connection.state(), STATE_CONNECTED);
    assert!(!connection.side.client_side());
    drop(tcp_stream);
    fixture.shutdown();
}

// reads frames until one matches (the server may send pings of its own in between)
async fn next_message(tcp_stream: &mut tokio::net::TcpStream, pred: impl Fn(&Message) -> bool) -> Message {
    loop {
        let (data, _op) = tokio::time::timeout(Duration::from_secs(5), wsutil::read_data(tcp_stream, ws::STATE_CLIENT_SIDE)).await.expect("no frame within 5s").unwrap();
        let mut dec = Message::default();
        let (_sub, rest) = dec.parse(&data).unwrap();
        if dec.op == OP_MERGED {
            if let Some(found) = find_in_merged(&dec, rest, &pred) {
                return found;
            }
            continue;
        }
        if pred(&dec) {
            return dec;
        }
    }
}

// merged: Seq messages as msgp bins; the first one that matches
fn find_in_merged(dec: &Message, mut rest: &[u8], pred: &impl Fn(&Message) -> bool) -> Option<Message> {
    let mut found = None;
    for _ in 0..dec.seq {
        let (one, value) = s3lite_msgp::read_bytes_zc(rest).unwrap();
        rest = value;
        let mut inner = Message::default();
        inner.parse(one).unwrap();
        if found.is_none() && pred(&inner) {
            found = Some(inner);
        }
    }
    found
}

// handshake, send a connect with the given host/token/time, return the connectResp
async fn try_connect(address: &str, host: &str, token: &str, time: std::time::SystemTime) -> ConnectResp {
    let (mut tcp_stream, _head) = websocket_handshake(address).await;
    let request = ConnectReq { id: [9u8; 16], host: host.to_string(), time, token: token.to_string() };
    let frame = Message { op: OP_CONNECT, payload: Some(request.marshal_msg(Vec::new()).unwrap()), ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    send_frame(&mut tcp_stream, frame).await;
    let (data, _) = wsutil::read_data(&mut tcp_stream, ws::STATE_CLIENT_SIDE).await.unwrap();
    decode_connect_response(&data)
}

async fn assert_rejected(address: &str, host: &str, token: &str, time: std::time::SystemTime, reason_part: &str) {
    let connect_resp = try_connect(address, host, token, time).await;
    assert!(!connect_resp.accepted);
    assert!(connect_resp.rejected_reason.contains(reason_part), "{}", connect_resp.rejected_reason);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rejected_connect_carries_a_reason() {
    let fixture = PeerFixture::start();
    let now = std::time::SystemTime::now();
    // unknown host (manager.go: "unknown incoming host: %v")
    assert_rejected(&fixture.address, "http://nobody:9000", "debug", now, "unknown incoming host").await;
    // bad token ("auth token: ...")
    assert_rejected(&fixture.address, &fixture.peer, "nope", now, "auth token").await;
    // clock skew above 5 minutes ("time difference too large between servers")
    assert_rejected(&fixture.address, &fixture.peer, "debug", now - Duration::from_secs(600), "time difference too large").await;
    fixture.shutdown();
}
