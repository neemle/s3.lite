use crate::internal::grid::*;
use s3lite_msgp as msgp;
use std::collections::HashMap;
use std::time::{Duration, SystemTime};
use crate::grid_wire_tests::message_connect::{hex, hx, t0};

#[test]
fn time_before_the_epoch_and_reference_zero_time() {
    // time.Time{} is year 1: seconds -62135596800 = 0xFFFFFFF1886E0900 (see DOS-83 inventory), nanoseconds 0.
    // The Rust "unset" time (UNIX_EPOCH) is written as that, and read back as UNIX_EPOCH.
    let ping_msg = PingMsg { time: SystemTime::UNIX_EPOCH };
    let encoded = ping_msg.marshal_msg(Vec::new()).unwrap();
    assert_eq!(hex(&encoded), "81a174c70c05fffffff1886e090000000000");
    let mut back = PingMsg { time: t0() };
    back.unmarshal_msg(&encoded).unwrap();
    assert_eq!(back.time, SystemTime::UNIX_EPOCH);
}

#[test]
fn uint8_newtypes_are_plain_msgp_uint8() {
    // msg_gen.go:34-38 / 86-90 / 138-142
    assert_eq!(hex(&OP_PONG.marshal_msg(Vec::new()).unwrap()), "04");
    assert_eq!(hex(&HandlerID(200).marshal_msg(Vec::new()).unwrap()), "ccc8");
    assert_eq!(hex(&(FLAG_EOF | FLAG_PAYLOAD_IS_ERR).marshal_msg(Vec::new()).unwrap()), "0a");
    let mut f = Flags(0);
    let bytes = hx("cc ff 01");
    let rest = f.unmarshal_msg(&bytes).unwrap();
    assert_eq!((f, rest), (Flags(255), &[1u8][..]));
}

// ---------------------------------------------------------------------------
// constants that are part of the protocol
// ---------------------------------------------------------------------------

fn assert_ops_are_numbered_from_one() {
    let ops = [OP_CONNECT, OP_CONNECT_RESPONSE, OP_PING, OP_PONG, OP_CONNECT_MUX, OP_MUX_CONNECT_ERROR, OP_DISCONNECT_CLIENT_MUX, OP_DISCONNECT_SERVER_MUX, OP_MUX_CLIENT_MSG, OP_MUX_SERVER_MSG, OP_UNBLOCK_SRV_MUX, OP_UNBLOCK_CL_MUX, OP_ACK_MUX, OP_REQUEST, OP_RESPONSE, OP_DISCONNECT, OP_MERGED];
    for (i, op) in ops.iter().enumerate() {
        assert_eq!(op.0 as usize, i + 1);
    }
}

fn assert_flag_bits_and_routes() {
    assert_eq!((FLAG_CR_CXXH3.0, FLAG_EOF.0, FLAG_STATELESS.0, FLAG_PAYLOAD_IS_ERR.0, FLAG_PAYLOAD_IS_ZERO.0, FLAG_SUBROUTE.0), (1, 2, 4, 8, 16, 32));
    assert_eq!(ROUTE_PATH.get(), "/s3lite/grid/v1");
    assert_eq!(ROUTE_LOCK_PATH.get(), "/s3lite/grid/lock/v1");
}

fn assert_test_handler_ids() {
    assert_eq!(HANDLER_TEST.0, 79);
    assert_eq!(HANDLER_TEST2.0, 80);
    assert_eq!(HANDLER_LAST.0, 81);
}

fn assert_timing_constants() {
    assert_eq!(CLIENT_PING_INTERVAL, Duration::from_secs(15));
    assert_eq!(CONN_PING_INTERVAL, Duration::from_secs(10));
    assert_eq!(CONN_WRITE_TIMEOUT, Duration::from_secs(3));
    assert_eq!(DEFAULT_DIAL_TIMEOUT, Duration::from_secs(2));
}

#[test]
fn ops_flags_and_routes() {
    assert_ops_are_numbered_from_one();
    assert_flag_bits_and_routes();
    assert_test_handler_ids();
    assert_timing_constants();
}

// ---------------------------------------------------------------------------
// the frames on the wire: websocket framing (RFC 6455 5.2) around the messages above
// ---------------------------------------------------------------------------

#[tokio::test]
async fn server_frames_are_unmasked_and_client_frames_masked() {
    // connection.go writeStream -> wsWriter.writeMessage: one FIN binary frame per grid message, masked when the
    // local side is the websocket client. Payload of 9 bytes: header 82 09.
    let message = Message { op: OP_CONNECT, ..Default::default() };
    let payload = message.marshal_msg(Vec::new()).unwrap();
    assert_eq!(payload.len(), 9);

    let mut out: Vec<u8> = Vec::new();
    wsutil::write_message(&mut out, ws::STATE_SERVER_SIDE, ws::OP_BINARY, payload.clone()).await.unwrap();
    assert_eq!(hex(&out), "8209".to_string() + &hex(&payload));

    let mut out: Vec<u8> = Vec::new();
    wsutil::write_message(&mut out, ws::STATE_CLIENT_SIDE, ws::OP_BINARY, payload.clone()).await.unwrap();
    // 0x82, 0x80|9, 4 mask bytes, 9 masked bytes
    assert_eq!(out.len(), 2 + 4 + 9);
    assert_eq!(out[0], 0x82);
    assert_eq!(out[1], 0x80 | 9);
    let mask = [out[2], out[3], out[4], out[5]];
    let unmasked: Vec<u8> = out[6..].iter().enumerate().map(|(i, byte)| byte ^ mask[i % 4]).collect();
    assert_eq!(unmasked, payload);
}

#[tokio::test]
async fn frame_length_encodings() {
    // 125 -> 1 byte, 126..=65535 -> 0x7e + u16, larger -> 0x7f + u64
    for (len, hdr) in [(125usize, "827d"), (126, "827e007e"), (65535, "827effff"), (65536, "827f0000000000010000")] {
        let mut out: Vec<u8> = Vec::new();
        wsutil::write_message(&mut out, ws::STATE_SERVER_SIDE, ws::OP_BINARY, vec![0xab; len]).await.unwrap();
        assert_eq!(hex(&out[..hdr.len() / 2]), hdr, "len {len}");
        assert_eq!(out.len(), hdr.len() / 2 + len);
    }
}

#[tokio::test]
async fn read_client_data_unmasks_a_hand_built_masked_frame() {
    // A client frame as gobwas/ws would write it: mask key 0x01020304 applied to the message bytes.
    let message = Message { op: OP_CONNECT, ..Default::default() };
    let payload = message.marshal_msg(Vec::new()).unwrap();
    let mask = [1u8, 2, 3, 4];
    let mut frame = hx("82 89 01020304");
    for (i, byte) in payload.iter().enumerate() {
        frame.push(byte ^ mask[i % 4]);
    }
    let (mut writer_end, mut byte) = tokio::io::duplex(1024);
    tokio::io::AsyncWriteExt::write_all(&mut writer_end, &frame).await.unwrap();
    let (got, op) = wsutil::read_client_data(&mut byte).await.unwrap();
    assert_eq!(op, ws::OP_BINARY);
    assert_eq!(got, payload);
}

#[tokio::test]
async fn read_data_joins_fragments_and_answers_ping_with_pong() {
    // fragment 1 (FIN=0, binary "ab"), a ping in between, continuation FIN=1 "cd"
    let frames = hx("0202 6162 8903 706e67 8002 6364");
    let (mut writer_end, mut reader_end) = tokio::io::duplex(1024);
    tokio::io::AsyncWriteExt::write_all(&mut writer_end, &frames).await.unwrap();
    // We are the client reading from a server: the pong we send is masked.
    let (got, op) = wsutil::read_data(&mut reader_end, ws::STATE_CLIENT_SIDE).await.unwrap();
    assert_eq!(got, b"abcd");
    assert_eq!(op, ws::OP_BINARY);
    let mut pong = [0u8; 2 + 4 + 3];
    tokio::io::AsyncReadExt::read_exact(&mut writer_end, &mut pong).await.unwrap();
    assert_eq!(pong[0], 0x8a);
    assert_eq!(pong[1], 0x80 | 3);
    let mask = [pong[2], pong[3], pong[4], pong[5]];
    let body: Vec<u8> = pong[6..].iter().enumerate().map(|(i, x)| x ^ mask[i % 4]).collect();
    assert_eq!(body, b"png");
}

#[test]
fn merged_message_layout() {
    // connection.go writeStream: OpMerged message with Seq = number of messages, followed by each queued message as a
    // msgp bin (msgp.AppendBytes). readStream: m.Seq messages, each msgp.ReadBytesZC.
    let ping_bytes = Message { op: OP_PING, mux_id: 1, ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    let pong_bytes = Message { op: OP_PONG, mux_id: 2, ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    let head = Message { op: OP_MERGED, seq: 2, ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    let mut wire = head.clone();
    wire = msgp::append_bytes(wire, &ping_bytes);
    wire = msgp::append_bytes(wire, &pong_bytes);
    // 97 | MuxID 0 | Seq 2 | Deadline 0 | Handler 0 | Op 0x11 | Flags 0 | nil payload
    assert_eq!(hex(&head), "97000200001100c400");

    let mut parsed_message = Message::default();
    let (sub, mut rest) = parsed_message.parse(&wire).unwrap();
    assert!(sub.is_none());
    assert_eq!((parsed_message.op, parsed_message.seq), (OP_MERGED, 2));
    let mut got = vec![];
    for _ in 0..parsed_message.seq {
        let (one, remaining) = msgp::read_bytes_zc(rest).unwrap();
        rest = remaining;
        let mut inner = Message::default();
        inner.parse(one).unwrap();
        got.push((inner.op, inner.mux_id));
    }
    assert_eq!(got, vec![(OP_PING, 1), (OP_PONG, 2)]);
    assert!(rest.is_empty());
}

#[test]
fn connection_level_ping_frame() {
    // connection.go writeStream: pingFrame = message{Op: OpPing, DeadlineMS: connPingInterval (10000 ms), Payload: pingMsg}
    // without base flags (so no CRC), MuxID 0.
    let ping = PingMsg { time: t0() }.marshal_msg(Vec::new()).unwrap();
    assert_eq!(ping.len(), 18);
    let frame = Message { op: OP_PING, deadline_ms: CONN_PING_INTERVAL.as_millis() as u32, payload: Some(ping.clone()), ..Default::default() };
    let encoded = frame.marshal_msg(Vec::new()).unwrap();
    // 97 | MuxID 00 | Seq 00 | Deadline 10000 = cd 2710 | Handler 00 | Op 03 | Flags 00 | bin8 0x12
    assert_eq!(hex(&encoded), format!("970000cd27100003 00c412{}", hex(&ping)).replace(' ', ""));
}

// ---------------------------------------------------------------------------
// opening handshake - RFC 6455 section 4 and gobwas/ws as used in grid.go / manager.go
// ---------------------------------------------------------------------------

#[test]
fn accept_key_matches_the_rfc6455_example() {
    // RFC 6455 section 1.3
    assert_eq!(ws_accept_key("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    assert_eq!(ws_new_key().len(), WS_NONCE_SIZE);
}

#[test]
fn client_request_text() {
    // grid.go ConnectWSWithRoutePath: URL = remote with http->ws + RoutePath; headers Authorization and X-S3lite-Time.
    let test_ws_parse_url = ws_parse_url("ws://node1:9000/s3lite/grid/v1").unwrap();
    assert_eq!((test_ws_parse_url.secure, test_ws_parse_url.address.as_str(), test_ws_parse_url.host_header.as_str(), test_ws_parse_url.request_uri.as_str()), (false, "node1:9000", "node1:9000", "/s3lite/grid/v1"));
    let request = ws_client_request(
        &test_ws_parse_url,
        "dGhlIHNhbXBsZSBub25jZQ==",
        &[("Authorization".to_string(), "Bearer abc".to_string()), ("X-S3lite-Time".to_string(), "1700000000123456789".to_string())],
    );
    let want = "GET /s3lite/grid/v1 HTTP/1.1\r\nHost: node1:9000\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nAuthorization: Bearer abc\r\nX-S3lite-Time: 1700000000123456789\r\n\r\n";
    assert_eq!(String::from_utf8(request).unwrap(), want);

    let test_ws_parse_url = ws_parse_url("wss://[::1]/s3lite/grid/lock/v1").unwrap();
    assert_eq!((test_ws_parse_url.secure, test_ws_parse_url.address.as_str(), test_ws_parse_url.host.as_str(), test_ws_parse_url.host_header.as_str()), (true, "[::1]:443", "::1", "[::1]"));
    let test_ws_parse_url = ws_parse_url("ws://10.0.0.1/s3lite/grid/v1").unwrap();
    assert_eq!(test_ws_parse_url.address, "10.0.0.1:80");
}

#[test]
fn server_reply_and_validation() {
    let key = "dGhlIHNhbXBsZSBub25jZQ==";
    let ok = |pairs: &[(&str, &str)]| -> HashMap<String, String> { pairs.iter().map(|(k, value)| (k.to_string(), value.to_string())).collect() };
    let good = ok(&[("upgrade", "websocket"), ("connection", "keep-alive, Upgrade"), ("sec-websocket-key", key), ("sec-websocket-version", "13")]);
    let accept = ws_server_handshake("GET", 1, 1, "node1:9000", &good).unwrap();
    assert_eq!(accept, "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    let hdrs = ws_server_response_headers(&accept);
    assert_eq!(hdrs[0], ("Upgrade".to_string(), "websocket".to_string()));
    assert_eq!(hdrs[2], ("Sec-WebSocket-Accept".to_string(), accept));
    assert_handshake_status_codes(good);
}

// status codes gobwas picks
fn assert_handshake_status_codes(good: HashMap<String, String>) {
    assert_eq!(ws_server_handshake("POST", 1, 1, "h", &good).unwrap_err().status, 405);
    assert_eq!(ws_server_handshake("GET", 1, 0, "h", &good).unwrap_err().status, 400);
    assert_eq!(ws_server_handshake("GET", 1, 1, "", &good).unwrap_err().status, 400);
    let mut pairs = good.clone();
    pairs.remove("upgrade");
    assert_eq!(ws_server_handshake("GET", 1, 1, "h", &pairs).unwrap_err().status, 400);
    let mut pairs = good.clone();
    pairs.insert("connection".into(), "close".into());
    assert_eq!(ws_server_handshake("GET", 1, 1, "h", &pairs).unwrap_err().status, 400);
    let mut pairs = good.clone();
    pairs.insert("sec-websocket-key".into(), "short".into());
    assert_eq!(ws_server_handshake("GET", 1, 1, "h", &pairs).unwrap_err().status, 400);
    let mut pairs = good;
    pairs.insert("sec-websocket-version".into(), "8".into());
    let error = ws_server_handshake("GET", 1, 1, "h", &pairs).unwrap_err();
    assert_eq!(error.status, 426);
    assert_eq!(error.header, vec![("Sec-WebSocket-Version".to_string(), "13".to_string())]);
}
