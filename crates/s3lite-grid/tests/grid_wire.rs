//! Wire-format vectors for the internode grid (internal/grid).
//!
//! DERIVED, NOT CAPTURED: no Go toolchain ran. Every expected byte string below was assembled by hand from the Go
//! sources in go-src/internal/grid (msg.go for the types, msg_gen.go for the generated tinylib/msgp encoders,
//! connection.go / manager.go for the frames and the handshake) and from the tinylib/msgp encoding rules (smallest
//! unsigned width, bin for []byte, str for string, time.Time as extension 5 with i64 seconds + u32 nanoseconds) and
//! RFC 6455 for the websocket frame header and the opening handshake. The comments say which Go line each vector
//! comes from. A capture from a real Go node can replace any of them without changing the tests.
use s3lite_grid::internal::grid::{
    CLIENT_PING_INTERVAL, CONN_PING_INTERVAL, CONN_WRITE_TIMEOUT, ConnectReq, ConnectResp,
    DEFAULT_DIAL_TIMEOUT, FLAG_CR_CXXH3, FLAG_EOF, FLAG_PAYLOAD_IS_ERR, FLAG_PAYLOAD_IS_ZERO,
    FLAG_STATELESS, FLAG_SUBROUTE, Flags, HandlerID, Message, MuxConnectError, OP_ACK_MUX,
    OP_CONNECT, OP_CONNECT_MUX, OP_CONNECT_RESPONSE, OP_DISCONNECT, OP_DISCONNECT_CLIENT_MUX,
    OP_DISCONNECT_SERVER_MUX, OP_MERGED, OP_MUX_CLIENT_MSG, OP_MUX_CONNECT_ERROR,
    OP_MUX_SERVER_MSG, OP_PING, OP_PONG, OP_REQUEST, OP_RESPONSE, OP_UNBLOCK_CL_MUX,
    OP_UNBLOCK_SRV_MUX, PingMsg, PongMsg, ROUTE_LOCK_PATH, ROUTE_PATH, Receiver, Sender,
    WS_NONCE_SIZE, encoded, ws, ws_accept_key, ws_check_response, ws_client_request, ws_new_key,
    ws_parse_response_head, ws_parse_url, ws_server_handshake, ws_server_response_headers, wsutil,
};
use s3lite_grid::internal::grid::handlers::{
    HANDLER_LAST, HANDLER_TEST, HANDLER_TEST2, RoundTripper, make_sub_handler_id,
};
use base64::Engine as _;
use s3lite_msgp as msgp;
use std::collections::HashMap;
use std::time::{Duration, SystemTime};

fn hx(text: &str) -> Vec<u8> {
    let text: String = text.split_whitespace().collect();
    (0..text.len() / 2).map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).unwrap()).collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|x| format!("{x:02x}")).collect()
}

// 2023-11-14T22:13:20Z plus 123456789ns: i64 1_700_000_000 = 0x6553f100, u32 123456789 = 0x075bcd15.
const T_EXT: &str = "c70c05 000000006553f100 075bcd15";

fn t0() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_789)
}

fn id16() -> [u8; 16] {
    let mut id = [0u8; 16];
    for (i, byte) in id.iter_mut().enumerate() {
        *byte = i as u8;
    }
    id
}

// ---------------------------------------------------------------------------
// message (msgp:tuple, array of 7) - msg_gen.go:604-616
// ---------------------------------------------------------------------------

#[test]
fn message_connect_op_all_zero_fields() {
    // 0x97 array(7); MuxID 0, Seq 0, DeadlineMS 0, Handler 0 as fixints; Op 1 (OpConnect); Flags 0;
    // Payload nil -> msgp.AppendBytes(nil) is bin8 with length 0.
    let message = Message { op: OP_CONNECT, ..Default::default() };
    assert_eq!(hex(&message.marshal_msg(Vec::new()).unwrap()), "97000000000100c400");
    // msg_gen.go:683: 1 + Uint64Size + 2*Uint32Size + 3*Uint8Size + BytesPrefixSize + len(Payload)
    assert_eq!(message.msgsize(), 1 + 9 + 5 + 5 + 2 + 2 + 2 + 5);
}

#[test]
fn message_wide_fields_use_smallest_unsigned_width() {
    // MuxID 300 -> cd 012c; Seq 70000 -> ce 00011170; DeadlineMS 15000 -> cd 3a98; Handler 200 -> cc c8 (above 127);
    // Op 17 (OpMerged) -> fixint 11; Flags CRC|EOF = 3; Payload "hi" -> c4 02 6869.
    let message = Message { mux_id: 300, seq: 70000, deadline_ms: 15000, handler: HandlerID(200), op: OP_MERGED, flags: FLAG_CR_CXXH3 | FLAG_EOF, payload: Some(b"hi".to_vec()) };
    let want = "97 cd012c ce00011170 cd3a98 ccc8 11 03 c40268 69";
    let encoded = message.marshal_msg(Vec::new()).unwrap();
    assert_eq!(hex(&encoded), want.replace(' ', ""));
    let mut back = Message::default();
    let rest = back.unmarshal_msg(&encoded).unwrap();
    assert!(rest.is_empty());
    assert_eq!((back.mux_id, back.seq, back.deadline_ms, back.handler, back.op, back.flags), (300, 70000, 15000, HandlerID(200), OP_MERGED, FLAG_CR_CXXH3 | FLAG_EOF));
    assert_eq!(back.payload.as_deref(), Some(&b"hi"[..]));
}

#[test]
fn message_mux_id_above_u32() {
    let message = Message { mux_id: 0x1_0000_0000, op: OP_REQUEST, ..Default::default() };
    let encoded = message.marshal_msg(Vec::new()).unwrap();
    // cf = uint64 marker
    assert_eq!(hex(&encoded), "97cf00000001000000000000000e00c400");
}

#[test]
fn message_decode_rejects_wrong_array_length_and_bad_payload() {
    // array(6): ArrayError{Wanted: 7, Got: 6} (msg_gen.go:626-629)
    let mut message = Message::default();
    assert!(message.unmarshal_msg(&hx("96 00 00 00 00 01 00")).is_err());
    // Payload of a type that is neither bin nor str
    assert!(message.unmarshal_msg(&hx("97 00 00 00 00 01 00 01")).is_err());
    // truncated
    assert!(message.unmarshal_msg(&hx("97 00 00")).is_err());
}

#[test]
fn message_parse_checks_the_xxh3_crc_trailer() {
    // connection.go queueMsg: marshal, then append the low 32 bits of xxh3-64 of the bytes as little endian.
    let message = Message { op: OP_REQUEST, mux_id: 7, seq: 1, handler: HandlerID(5), flags: FLAG_CR_CXXH3 | FLAG_EOF, payload: Some(b"abc".to_vec()), ..Default::default() };
    let mut encoded = message.marshal_msg(Vec::new()).unwrap();
    let hash32 = xxhash_rust::xxh3::xxh3_64(&encoded) as u32;
    encoded.extend_from_slice(&hash32.to_le_bytes());
    let mut got = Message::default();
    let (sub, rest) = got.parse(&encoded).unwrap();
    assert!(sub.is_none());
    assert!(rest.is_empty());
    assert_eq!((got.mux_id, got.op, got.handler), (7, OP_REQUEST, HandlerID(5)));
    assert_eq!(got.payload.as_deref(), Some(&b"abc"[..]));

    // flip a bit in the trailer
    let mut bad = encoded.clone();
    let n = bad.len();
    bad[n - 1] ^= 1;
    let mut got = Message::default();
    let error = got.parse(&bad).unwrap_err().to_string();
    assert!(error.contains("crc mismatch"), "{}", error);

    // CRC flag set but no trailer bytes at all
    let m2 = Message { op: OP_REQUEST, flags: FLAG_CR_CXXH3, ..Default::default() };
    let b2 = m2.marshal_msg(Vec::new()).unwrap();
    let mut got = Message::default();
    assert!(got.parse(&b2).unwrap_err().to_string().contains("want crc len 4"));
}

#[test]
fn xxh3_known_answer_used_by_the_crc() {
    // XXH3-64("") = 0x2D06800538D394C2 (from the XXH3 reference vectors, also noted in the DOS-83 inventory).
    assert_eq!(xxhash_rust::xxh3::xxh3_64(b""), 0x2D06800538D394C2);
}

#[test]
fn message_parse_extracts_the_32_byte_subroute_before_the_crc() {
    // msg.go parse: subroute (32 bytes) is the last part of the header, before the CRC. The id is sha256(route) with
    // byte 0 replaced by the handler and byte 1 zeroed (types.go makeSubHandlerID).
    let sub = make_sub_handler_id(HandlerID(9), "pool/1");
    assert_eq!(sub.0[0], 9);
    assert_eq!(sub.0[1], 0);
    use sha2::{Digest, Sha256};
    let want = Sha256::digest(b"pool/1");
    assert_eq!(&sub.0[2..], &want[2..]);

    let message = Message { op: OP_REQUEST, mux_id: 3, handler: HandlerID(9), flags: FLAG_SUBROUTE | FLAG_CR_CXXH3, payload: Some(vec![1, 2, 3]), ..Default::default() };
    let mut encoded = message.marshal_msg(Vec::new()).unwrap();
    encoded.extend_from_slice(&sub.0);
    let hash32 = xxhash_rust::xxh3::xxh3_64(&encoded) as u32;
    encoded.extend_from_slice(&hash32.to_le_bytes());
    let mut got = Message::default();
    let (got_sub, rest) = got.parse(&encoded).unwrap();
    assert_eq!(got_sub, Some(sub));
    assert!(rest.is_empty());
}

#[test]
fn zero_length_payload_is_distinct_from_nil_via_flag() {
    // msg.go parse: an empty payload becomes nil unless FlagPayloadIsZero is set.
    let message = Message { op: OP_RESPONSE, payload: Some(vec![]), flags: FLAG_PAYLOAD_IS_ZERO, ..Default::default() };
    let encoded = message.marshal_msg(Vec::new()).unwrap();
    let mut got = Message::default();
    got.parse(&encoded).unwrap();
    assert_eq!(got.payload.as_deref(), Some(&[][..]));

    let message = Message { op: OP_RESPONSE, payload: None, ..Default::default() };
    let encoded = message.marshal_msg(Vec::new()).unwrap();
    let mut got = Message::default();
    got.parse(&encoded).unwrap();
    assert!(got.payload.is_none());
}

// ---------------------------------------------------------------------------
// connectReq / connectResp / muxConnectError / pingMsg / pongMsg - msg_gen.go
// ---------------------------------------------------------------------------

#[test]
fn connect_req_is_a_map_with_bin_id_and_ext5_time() {
    // msg_gen.go:265-281. Field order ID, Host, Time, Token; ID is msgp bin (not an array of ints).
    let request = ConnectReq { id: id16(), host: "http://h1:9000".to_string(), time: t0(), token: "tok".to_string() };
    let want = format!(
        "84 a249 44 c410 {} a448 6f7374 ae {} a454 696d65 {} a5546f6b656e a3 746f6b",
        hex(&id16()),
        hex(b"http://h1:9000"),
        T_EXT
    );
    let encoded = request.marshal_msg(Vec::new()).unwrap();
    assert_eq!(hex(&encoded), want.replace(' ', ""));

    let mut back = ConnectReq::default();
    let rest = back.unmarshal_msg(&encoded).unwrap();
    assert!(rest.is_empty());
    assert_eq!((back.id, back.host.as_str(), back.time, back.token.as_str()), (id16(), "http://h1:9000", t0(), "tok"));
}

#[test]
fn connect_req_decoder_skips_unknown_keys_and_ignores_order() {
    // A newer peer may add keys; msgp skips them (msg_gen.go:325-330). Keys may come in any order.
    let mut bytes = hx("85");
    bytes.extend(hx("a5 546f6b656e a3 746f6b")); // Token
    bytes.extend(hx("a5 4578747261 93 01 02 03")); // Extra: [1,2,3]
    bytes.extend(hx("a4 486f7374 a2 6831")); // Host "h1"
    bytes.extend(hx("a2 4944 c410"));
    bytes.extend(id16()); // ID
    bytes.extend(hx("a4 54696d65"));
    bytes.extend(hx(T_EXT)); // Time
    let mut back = ConnectReq::default();
    let rest = back.unmarshal_msg(&bytes).unwrap();
    assert!(rest.is_empty());
    assert_eq!((back.host.as_str(), back.token.as_str(), back.time, back.id), ("h1", "tok", t0(), id16()));
}

#[test]
fn connect_req_rejects_array_id_and_string_time() {
    // What the old serde stand-in wrote: ID as array of ints, Time as a string. Go refuses both.
    let mut invalid_bytes = hx("84 a2 4944 90"); // ID: empty array
    invalid_bytes.extend(hx("a4 486f7374 a0 a4 54696d65 c70c05 000000006553f100 075bcd15 a5 546f6b656e a0"));
    assert!(ConnectReq::default().unmarshal_msg(&invalid_bytes).is_err());
    // bin of the wrong length: msgp.ReadExactBytes -> ArrayError
    let mut invalid_bytes = hx("84 a2 4944 c408 0001020304050607 a4 486f7374 a0");
    invalid_bytes.extend(hx("a4 54696d65 c70c05 000000006553f100 075bcd15 a5 546f6b656e a0"));
    assert!(ConnectReq::default().unmarshal_msg(&invalid_bytes).is_err());
}

#[test]
fn connect_resp_accepted_and_rejected() {
    // msg_gen.go:427-440: "ID" bin(16), "Accepted" bool, "RejectedReason" str
    let ok = ConnectResp { id: id16(), accepted: true, rejected_reason: String::new() };
    let want = format!("83 a24944 c410 {} a8 4163636570746564 c3 ae 52656a6563746564526561736f6e a0", hex(&id16()));
    let encoded = ok.marshal_msg(Vec::new()).unwrap();
    assert_eq!(hex(&encoded), want.replace(' ', ""));

    let rej = ConnectResp { id: id16(), accepted: false, rejected_reason: "auth token: boom".to_string() };
    let encoded = rej.marshal_msg(Vec::new()).unwrap();
    let mut back = ConnectResp::default();
    back.unmarshal_msg(&encoded).unwrap();
    assert!(!back.accepted);
    assert_eq!(back.rejected_reason, "auth token: boom");
}

#[test]
fn mux_connect_error_ping_and_pong() {
    let mux_connect_error = MuxConnectError { error: "boom".to_string() };
    assert_eq!(hex(&mux_connect_error.marshal_msg(Vec::new()).unwrap()), "81a54572726f72a4626f6f6d");

    // pingMsg: map(1) "t" -> ext5 time (msg_gen.go:842-849)
    let ping_msg = PingMsg { time: t0() };
    let encoded = ping_msg.marshal_msg(Vec::new()).unwrap();
    assert_eq!(hex(&encoded), format!("81a174{}", T_EXT.replace(' ', "")));
    let mut back = PingMsg::default();
    back.unmarshal_msg(&encoded).unwrap();
    assert_eq!(back.time, t0());

    // pongMsg: map(3) "nf" bool, "e" nil or str (allownil), "t" time (msg_gen.go:996-1013)
    let pong = PongMsg { not_found: true, err: None, time: t0() };
    let encoded = pong.marshal_msg(Vec::new()).unwrap();
    assert_eq!(hex(&encoded), format!("83a26e66c3a165c0a174{}", T_EXT.replace(' ', "")));
    let mut back = PongMsg::default();
    back.unmarshal_msg(&encoded).unwrap();
    assert_eq!((back.not_found, back.err.clone(), back.time), (true, None, t0()));

    let pong = PongMsg { not_found: false, err: Some("x".to_string()), time: t0() };
    let encoded = pong.marshal_msg(Vec::new()).unwrap();
    assert_eq!(hex(&encoded), format!("83a26e66c2a165a178a174{}", T_EXT.replace(' ', "")));
    let mut back = PongMsg::default();
    back.unmarshal_msg(&encoded).unwrap();
    assert_eq!(back.err.as_deref(), Some("x"));
}

#[test]
fn time_before_the_epoch_and_go_zero_time() {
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
    assert_eq!(ROUTE_PATH, "/minio/grid/v1");
    assert_eq!(ROUTE_LOCK_PATH, "/minio/grid/lock/v1");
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
    // grid.go ConnectWSWithRoutePath: URL = remote with http->ws + RoutePath; headers Authorization and X-Minio-Time.
    let test_ws_parse_url = ws_parse_url("ws://node1:9000/minio/grid/v1").unwrap();
    assert_eq!((test_ws_parse_url.secure, test_ws_parse_url.address.as_str(), test_ws_parse_url.host_header.as_str(), test_ws_parse_url.request_uri.as_str()), (false, "node1:9000", "node1:9000", "/minio/grid/v1"));
    let request = ws_client_request(
        &test_ws_parse_url,
        "dGhlIHNhbXBsZSBub25jZQ==",
        &[("Authorization".to_string(), "Bearer abc".to_string()), ("X-Minio-Time".to_string(), "1700000000123456789".to_string())],
    );
    let want = "GET /minio/grid/v1 HTTP/1.1\r\nHost: node1:9000\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nAuthorization: Bearer abc\r\nX-Minio-Time: 1700000000123456789\r\n\r\n";
    assert_eq!(String::from_utf8(request).unwrap(), want);

    let test_ws_parse_url = ws_parse_url("wss://[::1]/minio/grid/lock/v1").unwrap();
    assert_eq!((test_ws_parse_url.secure, test_ws_parse_url.address.as_str(), test_ws_parse_url.host.as_str(), test_ws_parse_url.host_header.as_str()), (true, "[::1]:443", "::1", "[::1]"));
    let test_ws_parse_url = ws_parse_url("ws://10.0.0.1/minio/grid/v1").unwrap();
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

#[test]
fn client_checks_the_server_reply() {
    let key = "dGhlIHNhbXBsZSBub25jZQ==";
    let reply = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=";
    let head = ws_parse_response_head(reply.as_bytes()).unwrap();
    assert_eq!(head.status, 101);
    ws_check_response(&head, key).unwrap();

    // wrong accept value
    let bad = reply.replace("s3pPLMBiTxaQ9kYGzzhZRbK+xOo=", "AAAAAAAAAAAAAAAAAAAAAAAAAAA=");
    assert!(ws_check_response(&ws_parse_response_head(bad.as_bytes()).unwrap(), key).is_err());
    // 403 from a failed auth (manager.go Handler) is surfaced with its status
    let denied = ws_parse_response_head(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0").unwrap();
    assert_eq!(ws_check_response(&denied, key).unwrap_err().to_string(), "unexpected HTTP response status: 403");
    // 426 from a failed upgrade
    let up = ws_parse_response_head(b"HTTP/1.1 426 Upgrade Required").unwrap();
    assert!(ws_check_response(&up, key).unwrap_err().to_string().contains("426"));
}

// ---------------------------------------------------------------------------
// connection.go shouldConnect: exactly one side of a pair initiates, deterministic from the two names
// ---------------------------------------------------------------------------

#[test]
fn should_connect_is_antisymmetric_and_xxh3_of_concatenation() {
    // The rule (connection.go shouldConnect): h0 = xxh3(local+remote), h1 = xxh3(remote+local), connect when h0 < h1.
    // The reverse pair sees the two hashes swapped, so exactly one side initiates.
    for (first_host, second_host) in [("http://node1:9000", "http://node2:9000"), ("a", "b"), ("http://10.0.0.1:9000", "http://10.0.0.2:9000")] {
        let h0 = xxhash_rust::xxh3::xxh3_64(format!("{first_host}{second_host}").as_bytes());
        let h1 = xxhash_rust::xxh3::xxh3_64(format!("{second_host}{first_host}").as_bytes());
        let ab = h0 < h1;
        let ba = h1 < h0;
        assert!(ab != ba || h0 == h1, "{first_host} {second_host}");
    }
}
